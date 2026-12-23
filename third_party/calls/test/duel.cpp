// Дзвінок двох процесів рушія: duel <kilogram-call> <filter.txt> <версія> [каталог для strace]
//
// Драйвер грає за ядро, звуковий сервер і камеру обох боків: переносить сигналізацію, дає кожному
// свій тон і свої кадри й перевіряє, що до співрозмовника дійшли саме вони, а після вимкнення камери
// чи мікрофона — нічого.
#include <fcntl.h>
#include <poll.h>
#include <sys/prctl.h>
#include <sys/random.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

#include <array>
#include <chrono>
#include <cmath>
#include <csignal>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <memory>
#include <sstream>
#include <string>
#include <thread>
#include <utility>
#include <vector>

#include "ring.h"

namespace {

using Clock = std::chrono::steady_clock;

constexpr uint32_t kWidth = 1280;
constexpr uint32_t kHeight = 720;
constexpr int kWindow = 4; // вікно аналізу звуку: 4 комірки, 40 мс
constexpr double kSecretTone = 2300;
constexpr int kNeedWindows = 40;
constexpr int kNeedFrames = 60;

[[noreturn]] void Fail(const std::string &why) {
    std::fprintf(stderr, "FAIL: %s\n", why.c_str());
    std::exit(1);
}

std::unique_ptr<kg::Ring> MakeRing(uint32_t slot, uint32_t count, int &fd) {
    fd = kg::Ring::Create(slot, count);
    auto ring = fd < 0 ? nullptr : kg::Ring::Attach(fd, slot);
    if (!ring) Fail("ring");
    return ring;
}

// Частка потужності вікна на частоті hz (алгоритм Герцеля): 1 — чистий тон.
double ToneShare(const std::vector<int16_t> &samples, double hz) {
    const double step = 2 * std::cos(2 * M_PI * hz / kg::kAudioRate);
    double a = 0, b = 0, energy = 0;
    for (const int16_t sample : samples) {
        const double next = sample + step * a - b;
        b = a;
        a = next;
        energy += double(sample) * sample;
    }
    if (energy < 1e4 * samples.size()) return 0; // майже тиша
    const double power = a * a + b * b - step * a * b;
    return power / (energy * samples.size() / 2);
}

struct Side {
    const char *name;
    double tone;
    uint8_t left, right, u, v; // кольори кадру — підпис боку

    pid_t pid = -1;
    int control = -1;
    std::unique_ptr<kg::Ring> microphone, speaker, camera, screen;

    std::string versions;
    int state = -1;
    uint64_t phase = 0;
    uint32_t sent_frames = 0;

    bool microphone_on = true, camera_on = false;
    uint64_t muted_at = 0;
    uint32_t camera_since = 0; // перший кадр після останнього ввімкнення камери

    // Що сказав рушій про співрозмовника: -1 — ще нічого.
    int peer_microphone = -1, peer_camera = -1;

    std::vector<int16_t> heard;
    int sound_windows = 0; // будь-який звук
    int good_windows = 0;
    int good_frames = 0;
    int bad_frames = 0;
    // За весь дзвінок.
    int wrong_windows = 0;
    int secret_windows = 0;
    int stale_frames = 0;
    int last_counter = -1;
    uint32_t seen_width = 0, seen_height = 0;
    std::vector<uint8_t> input;

    void Send(uint16_t kind, const std::vector<uint8_t> &body) const {
        const auto size = static_cast<uint32_t>(body.size());
        std::vector<uint8_t> frame = {uint8_t(size),       uint8_t(size >> 8), uint8_t(size >> 16),
                                      uint8_t(size >> 24), uint8_t(kind),      uint8_t(kind >> 8)};
        frame.insert(frame.end(), body.begin(), body.end());
        if (send(control, frame.data(), frame.size(), MSG_NOSIGNAL) != ssize_t(frame.size())) {
            Fail(std::string(name) + ": engine closed the control channel");
        }
    }

    void TurnMicrophone(bool on) {
        microphone_on = on;
        muted_at = phase;
        Send(4, {uint8_t(on)});
    }
    void TurnCamera(bool on) {
        camera_on = on;
        if (on) camera_since = sent_frames + 1;
        Send(5, {uint8_t(on)});
    }

    // Тон уривками по 250 мс: рівний тон шумозаглушувач WebRTC чесно прибрав би як шум. З вимкненим
    // мікрофоном — інший тон без пауз: його не має почути ніхто й ніколи. Спершу 200 мс тиші: доки
    // рушій отримає команду, мікрофон ще працює.
    void Speak() {
        microphone->Push([&](std::span<uint8_t> slot) {
            auto *out = reinterpret_cast<int16_t *>(slot.data());
            for (uint32_t i = 0; i < kg::kAudioSamples; ++i, ++phase) {
                const bool on = microphone_on ? phase / (kg::kAudioRate / 4) % 2 == 0
                                              : phase - muted_at > kg::kAudioRate / 5;
                const double hz = microphone_on ? tone : kSecretTone;
                out[i] = on ? int16_t(9000 * std::sin(2 * M_PI * hz * phase / kg::kAudioRate)) : 0;
            }
        });
    }

    // Верхня шоста кадру — 16 смуг, номер кадру в двійковому; решта — дві половини кольорів боку.
    void Film() {
        const uint32_t number = ++sent_frames & 0xffff;
        camera->Push([&](std::span<uint8_t> slot) {
            const kg::VideoSlot header{.width = kWidth, .height = kHeight, .rotation = 0, .reserved = 0};
            memcpy(slot.data(), &header, sizeof header);
            uint8_t *y = slot.data() + sizeof header;
            std::array<uint8_t, kWidth> bits, halves;
            for (uint32_t x = 0; x < kWidth; ++x) {
                bits[x] = number >> (x * 16 / kWidth) & 1 ? 210 : 40;
                halves[x] = x < kWidth / 2 ? left : right;
            }
            for (uint32_t row = 0; row < kHeight; ++row) {
                memcpy(y + size_t{row} * kWidth, row < kHeight / 6 ? bits.data() : halves.data(), kWidth);
            }
            uint8_t *chroma = y + size_t{kWidth} * kHeight;
            const size_t quarter = size_t{kWidth} * kHeight / 4;
            memset(chroma, u, quarter);
            memset(chroma + quarter, v, quarter);
        });
    }

    void Listen(const Side &peer) {
        speaker->Pop([&](std::span<const uint8_t> slot) {
            const auto *in = reinterpret_cast<const int16_t *>(slot.data());
            heard.insert(heard.end(), in, in + kg::kAudioSamples);
        });
        if (heard.size() < kWindow * kg::kAudioSamples) return;
        double energy = 0;
        for (const int16_t sample : heard) energy += double(sample) * sample;
        if (energy > 1e4 * heard.size()) ++sound_windows;
        if (ToneShare(heard, peer.tone) > 0.8) ++good_windows;
        if (ToneShare(heard, tone) > 0.2) ++wrong_windows;
        if (ToneShare(heard, kSecretTone) > 0.2) ++secret_windows;
        heard.clear();
    }

    void Watch(const Side &peer) {
        while (screen->Pop([&](std::span<const uint8_t> slot) { Check(slot, peer); })) {}
    }

    void Check(std::span<const uint8_t> slot, const Side &peer) {
        kg::VideoSlot header;
        memcpy(&header, slot.data(), sizeof header);
        const uint32_t w = header.width, h = header.height;
        if (w < 64 || h < 64 || kg::I420Size(w, h) > slot.size() - sizeof header) Fail("bad frame size");
        seen_width = w;
        seen_height = h;
        const uint8_t *y = slot.data() + sizeof header;
        const uint8_t *u_plane = y + size_t{w} * h;
        const uint8_t *v_plane = u_plane + size_t{(w + 1) / 2} * ((h + 1) / 2);
        const auto near = [](int a, int b) { return std::abs(a - b) <= 20; };
        const auto luma = [&](double x, double row) { return y[size_t(row * h) * w + size_t(x * w)]; };
        const size_t middle = size_t{h / 4} * ((w + 1) / 2) + w / 4;
        const bool colors = near(luma(0.25, 0.6), peer.left) && near(luma(0.75, 0.6), peer.right) &&
                            near(u_plane[middle], peer.u) && near(v_plane[middle], peer.v);
        int counter = 0;
        for (int bit = 0; bit < 16; ++bit) {
            if (luma((bit + 0.5) / 16, 1. / 12) > 125) counter |= 1 << bit;
        }
        if (colors && counter > last_counter && uint32_t(counter) <= peer.sent_frames) {
            ++good_frames;
            stale_frames += uint32_t(counter) < peer.camera_since;
            last_counter = counter;
        } else {
            ++bad_frames;
        }
    }

    int frames() const { return good_frames + bad_frames; }
    void Forget() { sound_windows = good_windows = good_frames = bad_frames = 0; }

    bool Knows(const Side &peer) const {
        return peer_microphone == peer.microphone_on && peer_camera == peer.camera_on;
    }
    bool Receives(const Side &peer) const {
        return Knows(peer) && good_windows >= kNeedWindows && good_frames >= kNeedFrames;
    }

    void Report() const {
        std::printf("  %s: state=%d, peer mic=%d camera=%d, windows sound=%d tone=%d own=%d secret=%d, "
                    "frames good=%d bad=%d stale=%d, last #%d, %ux%u\n",
                    name, state, peer_microphone, peer_camera, sound_windows, good_windows,
                    wrong_windows, secret_windows, good_frames, bad_frames, stale_frames,
                    last_counter, seen_width, seen_height);
    }
};

void Spawn(Side &side, const char *engine, const char *trace) {
    int control[2];
    if (socketpair(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0, control) != 0) Fail("socketpair");
    std::array<int, 5> fds{control[1]};
    // Довше за 200 мс тиші в Speak: вимкненого мікрофона рушій може не читати зовсім.
    side.microphone = MakeRing(kg::kAudioSlot, 64, fds[1]);
    side.speaker = MakeRing(kg::kAudioSlot, 16, fds[2]);
    side.camera = MakeRing(kg::kVideoSlot, 4, fds[3]);
    side.screen = MakeRing(kg::kVideoSlot, 4, fds[4]);
    side.pid = fork();
    if (side.pid < 0) Fail("fork");
    if (side.pid == 0) {
        prctl(PR_SET_PDEATHSIG, SIGKILL);
        constexpr std::array names{"KG_IPC_FD", "KG_MICROPHONE_FD", "KG_SPEAKER_FD", "KG_CAMERA_FD",
                                   "KG_SCREEN_FD"};
        for (size_t i = 0; i < fds.size(); ++i) {
            fcntl(fds[i], F_SETFD, 0);
            setenv(names[i], std::to_string(fds[i]).c_str(), 1);
        }
        if (trace) {
            const std::string out = std::string(trace) + "/" + side.name + ".strace";
            execlp("strace", "strace", "-f", "-qq", "-s", "128", "-o", out.c_str(), "--", engine, nullptr);
        } else {
            execl(engine, engine, nullptr);
        }
        _exit(127);
    }
    for (const int fd : fds) close(fd);
    side.control = control[0];
}

// Читає все, що є в каналі; сигналізацію передає співрозмовникові.
void Pump(Side &side, const Side &peer) {
    uint8_t chunk[65536];
    for (;;) {
        const ssize_t got = recv(side.control, chunk, sizeof chunk, MSG_DONTWAIT);
        if (got == 0) Fail(std::string(side.name) + ": engine exited");
        if (got < 0) break;
        side.input.insert(side.input.end(), chunk, chunk + got);
    }
    auto &in = side.input;
    while (in.size() >= 6) {
        const size_t size = in[0] | in[1] << 8 | in[2] << 16 | size_t{in[3]} << 24;
        if (in.size() < 6 + size) break;
        const std::vector<uint8_t> body(in.begin() + 6, in.begin() + 6 + ptrdiff_t(size));
        const uint16_t kind = uint16_t(in[4] | in[5] << 8);
        in.erase(in.begin(), in.begin() + 6 + ptrdiff_t(size));
        if (kind == 1) side.versions.assign(body.begin(), body.end());
        if (kind == 2) peer.Send(2, body);
        if (kind == 3 && body.size() == 1) side.state = body[0];
        if (kind == 4 && body.size() == 2) {
            side.peer_microphone = body[0];
            side.peer_camera = body[1];
        }
    }
}

// Тіло кадру Filter із filter.txt: рядок із числом інструкцій, далі інструкції «code jt jf k».
std::vector<uint8_t> ReadFilter(const char *path) {
    std::ifstream file(path);
    std::vector<uint8_t> body;
    std::string line;
    while (std::getline(file, line)) {
        if (line.empty() || line[0] == '#') continue;
        std::istringstream words(line);
        std::vector<uint32_t> n;
        for (uint32_t word; words >> word;) n.push_back(word);
        if (n.size() != 1 && n.size() != 4) Fail("bad filter file");
        body.insert(body.end(), {uint8_t(n[0]), uint8_t(n[0] >> 8)});
        if (n.size() == 1) continue;
        body.insert(body.end(), {uint8_t(n[1]), uint8_t(n[2]), uint8_t(n[3]), uint8_t(n[3] >> 8),
                                 uint8_t(n[3] >> 16), uint8_t(n[3] >> 24)});
    }
    if (body.empty()) Fail("no filter file");
    return body;
}

// Чи стоїть фільтр у кожному потоці: так само перевірятиме ядро, перш ніж дати ключ.
bool Confined(pid_t pid) {
    size_t threads = 0;
    for (const auto &task : std::filesystem::directory_iterator("/proc/" + std::to_string(pid) + "/task")) {
        std::ifstream status(task.path() / "status");
        std::string text{std::istreambuf_iterator<char>(status), {}};
        if (text.find("\nSeccomp:\t2\n") == std::string::npos) return false;
        ++threads;
    }
    return threads > 1;
}

} // namespace

int main(int argc, char **argv) {
    if (argc < 4) Fail("usage: duel <kilogram-call> <filter.txt> <version> [strace dir]");
    const std::vector<uint8_t> filter = ReadFilter(argv[2]);
    const std::string version = argv[3];
    const char *trace = argc > 4 ? argv[4] : nullptr;
    // На кожен етап. Під strace рушій повільніший.
    const auto limit = std::chrono::seconds(trace ? 90 : 40);

    Side alice{.name = "alice", .tone = 440, .left = 60, .right = 190, .u = 90, .v = 190};
    Side bob{.name = "bob", .tone = 1100, .left = 190, .right = 60, .u = 190, .v = 90};
    alice.camera_on = true;
    Spawn(alice, argv[1], trace);
    Spawn(bob, argv[1], trace);

    for (Side *side : {&alice, &bob}) side->Send(6, filter);
    const auto ready_by = Clock::now() + limit;
    while (alice.versions.empty() || bob.versions.empty()) {
        if (Clock::now() > ready_by) Fail("engine is not ready");
        Pump(alice, bob);
        Pump(bob, alice);
        std::this_thread::sleep_for(std::chrono::milliseconds(5));
    }
    // Під strace pid — самого strace.
    if (!trace && !(Confined(alice.pid) && Confined(bob.pid))) Fail("a thread without the filter");

    std::vector<uint8_t> key(256);
    if (getrandom(key.data(), key.size(), 0) != ssize_t(key.size())) Fail("getrandom");
    for (Side *side : {&alice, &bob}) {
        std::vector<uint8_t> body;
        body.reserve(512);
        body.push_back(uint8_t(version.size()));
        body.insert(body.end(), version.begin(), version.end());
        body.insert(body.end(), key.begin(), key.end());
        // P2P; alice дзвонить; мікрофони ввімкнено.
        body.push_back(uint8_t(2 | 4 | (side == &alice) | side->camera_on << 3));
        body.push_back(0);                             // серверів немає
        body.insert(body.end(), {0, 0});               // custom_parameters
        side->Send(1, body);
    }

    const auto start = Clock::now();
    auto tick = start;
    uint64_t ticks = 0;
    const auto step = [&] {
        Pump(alice, bob);
        Pump(bob, alice);
        for (Side *side : {&alice, &bob}) {
            Side &peer = side == &alice ? bob : alice;
            side->Speak();
            side->Listen(peer);
            if (ticks % 3 == 0) side->Film();
            side->Watch(peer);
        }
        ++ticks;
        tick += std::chrono::milliseconds(10);
        std::this_thread::sleep_until(tick);
    };
    const auto fail = [&](const std::string &why) {
        alice.Report();
        bob.Report();
        Fail(version + ": " + why);
    };
    const auto until = [&](const char *what, auto &&ready) {
        const auto begin = Clock::now();
        for (Side *side : {&alice, &bob}) side->Forget();
        while (!ready()) {
            if (Clock::now() - begin > limit) fail(std::string("timeout: ") + what);
            step();
        }
        return std::chrono::duration<double>(Clock::now() - begin).count();
    };
    const auto during = [&](std::chrono::milliseconds time) {
        for (Side *side : {&alice, &bob}) side->Forget();
        for (const auto end = Clock::now() + time; Clock::now() < end;) step();
    };

    const double connected = until("connect", [&] { return alice.state == 2 && bob.state == 2; });
    // Камеру bob вмикає вже в розмові: так голосовий дзвінок стає відеодзвінком.
    bob.TurnCamera(true);
    const auto all = [&] { return alice.Receives(bob) && bob.Receives(alice); };
    const double media = until("media", all);
    std::printf("%s: connected in %.1f s, media in %.1f s more (engine: %s)\n", version.c_str(),
                connected, media, alice.versions.c_str());
    alice.Report();
    bob.Report();

    // Один вимикає камеру, другий — мікрофон; решта має йти далі. Потім навпаки.
    for (const auto &[camera, voice] : {std::pair{&alice, &bob}, std::pair{&bob, &alice}}) {
        camera->TurnCamera(false);
        voice->TurnMicrophone(false);
        until("the peer learns what is off", [&] { return alice.Knows(bob) && bob.Knows(alice); });
        during(std::chrono::seconds(1)); // що вже було в дорозі
        during(std::chrono::seconds(2));
        const std::string off = std::string(camera->name) + " without camera, " + voice->name + " muted";
        if (voice->frames() > 0) fail(off + ": the camera still shows");
        if (camera->sound_windows > 0) fail(off + ": the microphone still sounds");
        if (voice->good_windows < 10) fail(off + ": the other voice is lost");
        if (camera->good_frames < 10) fail(off + ": the other camera is lost");

        camera->TurnCamera(true);
        voice->TurnMicrophone(true);
        std::printf("  %s; back in %.1f s\n", off.c_str(), until("media after switching on", all));
        alice.Report();
        bob.Report();
    }
    if (alice.wrong_windows + bob.wrong_windows > 0) Fail("a side hears its own tone");
    if (alice.secret_windows + bob.secret_windows > 0) Fail("a muted microphone was heard");
    if (alice.stale_frames + bob.stale_frames > 0) Fail("frames taken while the camera was off");

    for (const Side *side : {&alice, &bob}) side->Send(3, {});
    for (Side *side : {&alice, &bob}) {
        int status = 0;
        const auto deadline = Clock::now() + std::chrono::seconds(10);
        while (waitpid(side->pid, &status, WNOHANG) == 0) {
            if (Clock::now() > deadline) Fail(std::string(side->name) + ": engine did not stop");
            std::this_thread::sleep_for(std::chrono::milliseconds(20));
        }
        if (!WIFEXITED(status) || WEXITSTATUS(status) != 0) {
            Fail(std::string(side->name) + ": exit status " + std::to_string(status));
        }
    }
    return 0;
}
