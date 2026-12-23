// Кільце в спільній пам'яті: один письменник, один читач, комірки однакового розміру.
//
// Через кільця рушій бере звук і кадри камери й віддає отримане: до звукового сервера чи камери в
// нього доступу немає. Інший бік — окремий процес, йому не віримо:
// - розмітку читаємо раз, під час під'єднання, і звіряємо з розміром файла;
// - пам'ять мусить мати печатку F_SEAL_SHRINK, інакше інший бік урізав би її під нами (SIGBUS);
// - свій індекс тримаємо в себе, чужий перевіряємо при кожному читанні.
//
// Розмітка: RingHeader, з зсуву kRingData — slot_count комірок по slot_size байтів. Індекси лише
// зростають (за модулем 2^32), комірка — index % slot_count.
#pragma once

#include <fcntl.h>
#include <linux/futex.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <time.h>
#include <unistd.h>

#include <atomic>
#include <cerrno>
#include <climits>
#include <cstdint>
#include <memory>
#include <span>

namespace kg {

constexpr uint32_t kRingMagic = 0x3152474b; // "KGR1"
constexpr uint32_t kRingMaxSlots = 64;
constexpr uint32_t kRingMaxSlotSize = 4 * 1024 * 1024;
constexpr size_t kRingData = 4096;
constexpr int kRingSeals = F_SEAL_SHRINK | F_SEAL_GROW;

struct RingHeader {
    uint32_t magic;
    uint32_t slot_size;
    uint32_t slot_count; // степінь двійки
    // Окремі лінії кешу: інакше письменник і читач заважали б одне одному на кожній комірці.
    alignas(64) std::atomic<uint32_t> head; // скільки комірок записано
    alignas(64) std::atomic<uint32_t> tail; // скільки прочитано
};
static_assert(sizeof(RingHeader) <= kRingData);
static_assert(std::atomic<uint32_t>::is_always_lock_free);

// Комірка звуку: 10 мс, 48 кГц, моно, s16.
constexpr uint32_t kAudioRate = 48000;
constexpr uint32_t kAudioSamples = kAudioRate / 100;
constexpr uint32_t kAudioSlot = kAudioSamples * sizeof(int16_t);

// Комірка відео: заголовок, далі щільний I420 (Y, U, V).
struct VideoSlot {
    uint32_t width;
    uint32_t height;
    uint32_t rotation; // 0, 90, 180, 270
    uint32_t reserved;
};
constexpr uint32_t kVideoPixels = 1280 * 720;
constexpr uint32_t kVideoSlot = sizeof(VideoSlot) + kVideoPixels * 3 / 2;

constexpr size_t I420Size(uint32_t width, uint32_t height) {
    const size_t chroma = size_t{(width + 1) / 2} * ((height + 1) / 2);
    return size_t{width} * height + 2 * chroma;
}

class Ring {
public:
    // Нове кільце; -1, якщо не вийшло. Створює його бік, що володіє пристроєм.
    static int Create(uint32_t slot_size, uint32_t slot_count) {
        const int fd = memfd_create("kg-ring", MFD_CLOEXEC | MFD_ALLOW_SEALING);
        if (fd < 0) return -1;
        const RingHeader header{.magic = kRingMagic, .slot_size = slot_size, .slot_count = slot_count};
        const off_t size = kRingData + off_t{slot_size} * slot_count;
        if (ftruncate(fd, size) != 0 || pwrite(fd, &header, sizeof header, 0) != sizeof header ||
            fcntl(fd, F_ADD_SEALS, kRingSeals | F_SEAL_SEAL) != 0) {
            close(fd);
            return -1;
        }
        return fd;
    }

    // Під'єднує кільце з комірками рівно slot_size. Дескриптор лишається викликачеві.
    static std::unique_ptr<Ring> Attach(int fd, uint32_t slot_size) {
        struct stat st {};
        const int seals = fcntl(fd, F_GET_SEALS);
        if (seals < 0 || (seals & kRingSeals) != kRingSeals || fstat(fd, &st) != 0) return nullptr;
        RingHeader header{};
        if (pread(fd, &header, sizeof header, 0) != sizeof header) return nullptr;
        const uint32_t count = header.slot_count;
        if (header.magic != kRingMagic || header.slot_size != slot_size ||
            slot_size > kRingMaxSlotSize || count == 0 || count > kRingMaxSlots ||
            (count & (count - 1)) != 0) {
            return nullptr;
        }
        const size_t size = kRingData + size_t{slot_size} * count;
        if (st.st_size < 0 || static_cast<size_t>(st.st_size) != size) return nullptr;
        void *map = mmap(nullptr, size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
        if (map == MAP_FAILED) return nullptr;
        return std::unique_ptr<Ring>(new Ring(static_cast<uint8_t *>(map), size, slot_size, count));
    }

    ~Ring() { munmap(map_, size_); }
    Ring(const Ring &) = delete;
    Ring &operator=(const Ring &) = delete;

    // Письменник: віддає комірку в fill(std::span<uint8_t>); false — місця немає, комірку втрачено.
    template <typename F>
    bool Push(F &&fill) {
        if (Queued() >= slot_count_) return false;
        fill(std::span<uint8_t>(Slot(index_), slot_size_));
        Advance(header()->head);
        return true;
    }

    // Читач: віддає комірку в take(std::span<const uint8_t>); false — порожньо.
    //
    // Вміст під час take може мінятись: усе, від чого залежить доступ до пам'яті, спершу копіюють.
    template <typename F>
    bool Pop(F &&take) {
        const uint32_t ready = Available();
        if (ready == 0) return false;
        take(std::span<const uint8_t>(Slot(index_), slot_size_));
        Advance(header()->tail);
        return true;
    }

    // Читач: якщо чекає понад most комірок, викидає всі, крім keep найсвіжіших.
    void Drop(uint32_t most = 0, uint32_t keep = 0) {
        if (const uint32_t ready = Available(); ready > most && ready > keep) {
            index_ += ready - keep - 1;
            Advance(header()->tail);
        }
    }

    // Письменник: чекає, доки читач лишить у черзі менше ніж limit комірок.
    void WaitQueuedBelow(uint32_t limit, int timeout_ms) {
        const uint32_t tail = header()->tail.load(std::memory_order_acquire);
        if (index_ - tail >= limit) Wait(header()->tail, tail, timeout_ms);
    }

    // Читач: чекає, доки з'явиться комірка.
    void WaitAvailable(int timeout_ms) {
        const uint32_t head = header()->head.load(std::memory_order_acquire);
        if (head == index_) Wait(header()->head, head, timeout_ms);
    }

private:
    Ring(uint8_t *map, size_t size, uint32_t slot_size, uint32_t slot_count)
    : map_(map), size_(size), slot_size_(slot_size), slot_count_(slot_count) {}

    RingHeader *header() { return reinterpret_cast<RingHeader *>(map_); }
    uint8_t *Slot(uint32_t index) {
        return map_ + kRingData + size_t{index & (slot_count_ - 1)} * slot_size_;
    }

    // Чужий індекс поза можливим — інший бік зламаний: письменник вважає кільце повним.
    uint32_t Queued() { return index_ - header()->tail.load(std::memory_order_acquire); }
    // А читач стає врівень із ним і читає далі.
    uint32_t Available() {
        const uint32_t head = header()->head.load(std::memory_order_acquire);
        if (head - index_ > slot_count_) index_ = head;
        return head - index_;
    }

    void Advance(std::atomic<uint32_t> &shared) {
        shared.store(++index_, std::memory_order_release);
        // Без FUTEX_PRIVATE_FLAG: чекає інший процес.
        syscall(SYS_futex, &shared, FUTEX_WAKE, INT_MAX, nullptr, nullptr, 0);
    }

    static void Wait(std::atomic<uint32_t> &shared, uint32_t seen, int timeout_ms) {
        const timespec timeout{.tv_sec = timeout_ms / 1000,
                               .tv_nsec = long{timeout_ms % 1000} * 1'000'000};
        syscall(SYS_futex, &shared, FUTEX_WAIT, seen, &timeout, nullptr, 0);
    }

    uint8_t *const map_;
    const size_t size_;
    const uint32_t slot_size_;
    const uint32_t slot_count_;
    uint32_t index_ = 0;
};

} // namespace kg
