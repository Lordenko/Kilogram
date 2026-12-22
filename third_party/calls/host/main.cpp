// kilogram-call — процес рушія одного дзвінка.
//
// Дескриптори від ядра — за номерами в змінних середовища: канал керування й кільця. Кільця камери
// може не бути. Кадри каналу — як у kg-ipc: довжина u32 LE, вид u16 LE, тіло. Канал закрився чи
// прийшло щось незрозуміле — процес завершується.
#include <fcntl.h>
#include <sys/prctl.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <sys/syscall.h>
#include <unistd.h>

#include <cerrno>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <string>
#include <vector>

#include "kg_call.h"

namespace {

// Номер відкритого дескриптора зі змінної; -1 — ядро його не дало.
int Given(const char *name) {
    const char *text = getenv(name);
    const int fd = text ? atoi(text) : -1;
    return fd > 2 && fcntl(fd, F_GETFD) >= 0 ? fd : -1;
}

const int kControl = Given("KG_IPC_FD");
const int kMicrophone = Given("KG_MICROPHONE_FD");
const int kSpeaker = Given("KG_SPEAKER_FD");
const int kCamera = Given("KG_CAMERA_FD");
const int kScreen = Given("KG_SCREEN_FD");

constexpr size_t kMaxBody = 64 * 1024;

// Filter — перший кадр, до ключа. Microphone і Camera — тіло u8: 0 чи 1. RemoteMedia — два u8: мікрофон і камера співрозмовника.
enum class ToEngine : uint16_t {
    Config = 1,
    Signaling = 2,
    Stop = 3,
    Microphone = 4,
    Camera = 5,
    Filter = 6,
};
enum class FromEngine : uint16_t { Ready = 1, Signaling = 2, State = 3, RemoteMedia = 4 };

bool ReadAll(void *to, size_t size) {
    auto *out = static_cast<uint8_t *>(to);
    while (size > 0) {
        const ssize_t got = read(kControl, out, size);
        if (got < 0 && errno == EINTR) continue;
        if (got <= 0) return false;
        out += got;
        size -= static_cast<size_t>(got);
    }
    return true;
}

bool ReadFrame(ToEngine &kind, std::vector<uint8_t> &body) {
    uint8_t head[6];
    if (!ReadAll(head, sizeof head)) return false;
    const uint32_t size = head[0] | head[1] << 8 | head[2] << 16 | uint32_t{head[3]} << 24;
    if (size > kMaxBody) return false;
    kind = static_cast<ToEngine>(head[4] | head[5] << 8);
    body.resize(size);
    return ReadAll(body.data(), size);
}

// Кличуть і потоки рушія. Ядро зникло — далі працювати ні для кого.
void WriteFrame(FromEngine kind, const void *body, size_t size) {
    static std::mutex mutex;
    const uint16_t code = static_cast<uint16_t>(kind);
    std::vector<uint8_t> frame = {uint8_t(size),       uint8_t(size >> 8), uint8_t(size >> 16),
                                  uint8_t(size >> 24), uint8_t(code),      uint8_t(code >> 8)};
    const auto *bytes = static_cast<const uint8_t *>(body);
    frame.insert(frame.end(), bytes, bytes + size);
    const std::lock_guard lock(mutex);
    for (size_t sent = 0; sent < frame.size();) {
        const ssize_t put = send(kControl, frame.data() + sent, frame.size() - sent, MSG_NOSIGNAL);
        if (put < 0 && errno == EINTR) continue;
        if (put <= 0) _exit(1);
        sent += static_cast<size_t>(put);
    }
}

// Розбір тіла Config; ok стає false, щойно чогось бракує.
class Reader {
public:
    explicit Reader(const std::vector<uint8_t> &body) : at_(body.data()), left_(body.size()) {}

    const uint8_t *Bytes(size_t size) {
        if (size > left_) {
            ok = false;
            return nullptr;
        }
        const uint8_t *bytes = at_;
        at_ += size;
        left_ -= size;
        return bytes;
    }
    uint8_t U8() {
        const uint8_t *bytes = Bytes(1);
        return bytes ? bytes[0] : 0;
    }
    uint16_t U16() {
        const uint8_t *bytes = Bytes(2);
        return bytes ? static_cast<uint16_t>(bytes[0] | bytes[1] << 8) : 0;
    }
    std::string Text(size_t size) {
        const uint8_t *bytes = Bytes(size);
        return bytes ? std::string(reinterpret_cast<const char *>(bytes), size) : std::string();
    }
    bool Finished() const { return ok && left_ == 0; }

    bool ok = true;

private:
    const uint8_t *at_;
    size_t left_;
};

// Config: версія (u8 + байти), ключ (256), прапорці (1 — вихідний, 2 — P2P, 4 — мікрофон увімкнено,
// 8 — камеру ввімкнено), сервери (u8; кожен — id u8, прапорці u8: 1 — TURN, 2 — TCP; порт u16; host,
// login, password — u8 + байти), custom_parameters (u16 + байти).
kg_call *Start(const std::vector<uint8_t> &body) {
    Reader in(body);
    const std::string version = in.Text(in.U8());
    const uint8_t *key = in.Bytes(KG_CALL_KEY_SIZE);
    const uint8_t flags = in.U8();

    struct Server {
        uint8_t id, flags;
        uint16_t port;
        std::string host, login, password;
    };
    std::vector<Server> servers(in.U8());
    for (auto &server : servers) {
        server.id = in.U8();
        server.flags = in.U8();
        server.port = in.U16();
        server.host = in.Text(in.U8());
        server.login = in.Text(in.U8());
        server.password = in.Text(in.U8());
    }
    const std::string custom = in.Text(in.U16());
    if (!in.Finished()) return nullptr;

    std::vector<kg_call_server> list;
    for (const auto &server : servers) {
        list.push_back({.host = server.host.c_str(),
                        .login = server.login.c_str(),
                        .password = server.password.c_str(),
                        .port = server.port,
                        .id = server.id,
                        .is_turn = uint8_t(server.flags & 1),
                        .is_tcp = uint8_t(server.flags >> 1 & 1)});
    }
    const kg_call_config config{
        .version = version.c_str(),
        .key = key,
        .custom_parameters = custom.c_str(),
        .servers = list.data(),
        .server_count = list.size(),
        .is_outgoing = uint8_t(flags & 1),
        .enable_p2p = uint8_t(flags >> 1 & 1),
        .microphone_on = uint8_t(flags >> 2 & 1),
        .camera_on = uint8_t(flags >> 3 & 1),
        .microphone_fd = kMicrophone,
        .speaker_fd = kSpeaker,
        .camera_fd = kCamera,
        .screen_fd = kScreen,
        .context = nullptr,
        .on_signaling = [](void *, const uint8_t *data,
                           size_t size) { WriteFrame(FromEngine::Signaling, data, size); },
        .on_state = [](void *, int state) {
            const auto code = static_cast<uint8_t>(state);
            WriteFrame(FromEngine::State, &code, 1);
        },
        .on_remote_media = [](void *, int microphone_on, int camera_on) {
            const uint8_t on[] = {uint8_t(microphone_on), uint8_t(camera_on)};
            WriteFrame(FromEngine::RemoteMedia, on, sizeof on);
        },
    };
    return kg_call_start(&config);
}

// Фільтр seccomp від ядра (kg-platform-linux/src/seccomp.rs): програми BPF одна за одною — число
// інструкцій u16, далі інструкції по 8 байтів. TSYNC — на всі потоки: WebRTC їх уже створив. Без жодної
// програми, з обрізаною чи відхиленою ядром ОС рушій не працює.
bool Confine(const std::vector<uint8_t> &body) {
    static_assert(sizeof(sock_filter) == 8);
    // Без цього фільтр вимагає прав адміністратора. Перевірці syscalls (test/syscalls.py) це мітка
    // кінця ініціалізації.
    if (body.empty() || prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0) return false;
    for (Reader in(body); !in.Finished();) {
        std::vector<sock_filter> steps(in.U16());
        const uint8_t *bytes = in.Bytes(steps.size() * sizeof(sock_filter));
        if (steps.empty() || !bytes) return false;
        memcpy(steps.data(), bytes, steps.size() * sizeof(sock_filter));
        const sock_fprog program{.len = static_cast<unsigned short>(steps.size()), .filter = steps.data()};
        // Не нуль — і номер потоку, який фільтра не прийняв.
        if (syscall(SYS_seccomp, SECCOMP_SET_MODE_FILTER, SECCOMP_FILTER_FLAG_TSYNC, &program) != 0) {
            return false;
        }
    }
    return true;
}

#ifdef KG_CALL_DEV
// За цією міткою test/binary.py бачить, що збірка — не для пакета (AUDIT.md S91).
__attribute__((used)) const char kDevBuild[] = "KG_DEV_CALL_ENGINE";
#endif

// До першого рядка чужого коду: ні дампа пам'яті, ні тексту бібліотек назовні (інваріант 8).
bool Harden() {
    const rlimit none{0, 0};
    if (prctl(PR_SET_DUMPABLE, 0) != 0 || setrlimit(RLIMIT_CORE, &none) != 0) return false;
#ifndef KG_CALL_DEV
    const int null = open("/dev/null", O_RDWR | O_CLOEXEC);
    if (null < 0) return false;
    for (int fd = 0; fd <= 2; ++fd) {
        if (dup2(null, fd) < 0) return false;
    }
    if (null > 2) close(null);
#endif
    return true;
}

} // namespace

int main() {
    if (!Harden() || kg_call_init() != 0) return 1;
    ToEngine kind{};
    std::vector<uint8_t> body;
    // До цієї точки — ні ключа, ні байта з мережі.
    if (!ReadFrame(kind, body) || kind != ToEngine::Filter || !Confine(body)) return 1;
    WriteFrame(FromEngine::Ready, kg_call_versions(), strlen(kg_call_versions()));

    if (!ReadFrame(kind, body) || kind != ToEngine::Config) return 1;
    kg_call *call = Start(body);
    explicit_bzero(body.data(), body.size());
    if (!call) return 1;

    int code = 1;
    while (ReadFrame(kind, body)) {
        if (kind == ToEngine::Signaling) {
            kg_call_receive_signaling(call, body.data(), body.size());
        } else if (kind == ToEngine::Microphone && body.size() == 1 && body[0] <= 1) {
            kg_call_set_microphone(call, body[0]);
        } else if (kind == ToEngine::Camera && body.size() == 1 && body[0] <= 1) {
            kg_call_set_camera(call, body[0]);
        } else {
            code = kind == ToEngine::Stop ? 0 : 1;
            break;
        }
    }
    kg_call_stop(call);
    // Повз деструктори статичних об'єктів: потоки WebRTC ще живі.
    _exit(code);
}
