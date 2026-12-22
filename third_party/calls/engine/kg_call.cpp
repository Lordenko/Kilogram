#include "kg_call.h"

#include <arpa/inet.h>
#include <openssl/crypto.h>
#include <openssl/ssl.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstring>
#include <memory>
#include <string>

#include "FakeAudioDeviceModule.h"
#include "Instance.h"
#include "StaticThreads.h"
#include "VideoCaptureInterface.h"
#include "api/video/i420_buffer.h"
#include "api/video/video_frame.h"
#include "api/video/video_sink_interface.h"
#include "platform.h"
#include "ring.h"
#include "rtc_base/event.h"
#include "rtc_base/ssl_stream_adapter.h"
#include "rtc_base/thread.h"
#include "v2/InstanceV2Impl.h"
#include "v2/InstanceV2ReferenceImpl.h"

namespace kg {
namespace {

// Скільки готового звуку тримати в кільці: менше — тріск, більше — затримка.
constexpr uint32_t kPlayoutQueue = 3;
// Скільки сказаного терпіти в кільці мікрофона й скільки з нього лишити. Читають і пишуть його в
// одному темпі, тож раз накопичене не розсмокталось би до кінця розмови.
constexpr uint32_t kMicrophoneQueue = 8;
constexpr uint32_t kMicrophoneKeep = 2;

// Темп мікрофона задає інший бік кільця, а не наш таймер: годинник звукової карти інший, і розбіжність
// накопичувалась би.
class Microphone final : public tgcalls::FakeAudioDeviceModule::Recorder {
public:
    Microphone(std::shared_ptr<Ring> ring, bool on) : ring_(std::move(ring)), on_(on) {}

    // Сказане з вимкненим мікрофоном не доходить навіть до WebRTC: його вимкнення діє пізніше, а при
    // ввімкненні пропустило б те, що вже в черзі. InstanceV2Impl вимкненого мікрофона й не читає,
    // тож перед першим читанням кільце очищується.
    void Turn(bool on) {
        if (on && !on_) drop_ = true;
        on_ = on;
    }

    tgcalls::AudioFrame Record() override {
        const bool on = on_;
        if (on && drop_.exchange(false)) ring_->Drop();
        ring_->Drop(kMicrophoneQueue, kMicrophoneKeep);
        ring_->WaitAvailable(20);
        const bool ready = ring_->Pop([&](std::span<const uint8_t> slot) {
            if (on) {
                memcpy(samples_.data(), slot.data(), kAudioSlot);
            } else {
                samples_.fill(0);
            }
        });
        return {.audio_samples = samples_.data(),
                .num_samples = ready ? kAudioSamples : 0,
                .bytes_per_sample = sizeof(int16_t),
                .num_channels = 1,
                .samples_per_sec = kAudioRate,
                .elapsed_time_ms = 0,
                .ntp_time_ms = 0};
    }
    int32_t WaitForUs() override { return 0; }

private:
    const std::shared_ptr<Ring> ring_;
    std::array<int16_t, kAudioSamples> samples_{};
    std::atomic<bool> on_;
    std::atomic<bool> drop_{false};
};

class Speaker final : public tgcalls::FakeAudioDeviceModule::Renderer {
public:
    explicit Speaker(std::shared_ptr<Ring> ring) : ring_(std::move(ring)) {}

    bool Render(const tgcalls::AudioFrame &frame) override {
        if (frame.num_samples != kAudioSamples || frame.num_channels != 1) return false;
        return ring_->Push([&](std::span<uint8_t> slot) {
            memcpy(slot.data(), frame.audio_samples, kAudioSlot);
        });
    }
    int32_t WaitForUs() override {
        ring_->WaitQueuedBelow(kPlayoutQueue, 20);
        return 0;
    }

private:
    const std::shared_ptr<Ring> ring_;
};

class Screen final : public webrtc::VideoSinkInterface<webrtc::VideoFrame> {
public:
    explicit Screen(std::shared_ptr<Ring> ring) : ring_(std::move(ring)) {}

    void OnFrame(const webrtc::VideoFrame &frame) override {
        webrtc::scoped_refptr<const webrtc::I420BufferInterface> image =
            frame.video_frame_buffer()->ToI420();
        if (!image) return;
        uint32_t width = image->width();
        uint32_t height = image->height();
        if (I420Size(width, height) > kVideoSlot - sizeof(VideoSlot)) {
            // Розмір обирає співрозмовник: більше за комірку — зменшити, а не чорний екран.
            const double scale = std::sqrt(double(kVideoPixels) / (double(width) * height));
            width = std::max<uint32_t>(2, uint32_t(width * scale) & ~1u);
            height = std::max<uint32_t>(2, uint32_t(height * scale) & ~1u);
            if (I420Size(width, height) > kVideoSlot - sizeof(VideoSlot)) return;
            auto smaller = webrtc::I420Buffer::Create(width, height);
            smaller->ScaleFrom(*image);
            image = smaller;
        }
        ring_->Push([&](std::span<uint8_t> slot) {
            const VideoSlot header{.width = width,
                                   .height = height,
                                   .rotation = static_cast<uint32_t>(frame.rotation()),
                                   .reserved = 0};
            memcpy(slot.data(), &header, sizeof header);
            uint8_t *out = slot.data() + sizeof header;
            const auto plane = [&](const uint8_t *data, int stride, uint32_t w, uint32_t h) {
                for (uint32_t row = 0; row < h; ++row, out += w, data += stride) memcpy(out, data, w);
            };
            plane(image->DataY(), image->StrideY(), width, height);
            plane(image->DataU(), image->StrideU(), (width + 1) / 2, (height + 1) / 2);
            plane(image->DataV(), image->StrideV(), (width + 1) / 2, (height + 1) / 2);
        });
    }

private:
    const std::shared_ptr<Ring> ring_;
};

bool IsAddress(const char *host) {
    in6_addr address;
    return inet_pton(AF_INET, host, &address) == 1 || inet_pton(AF_INET6, host, &address) == 1;
}

std::string Text(const char *text) { return text ? text : ""; }

std::shared_ptr<tgcalls::VideoCaptureInterface> Capture(const std::shared_ptr<Ring> &camera) {
    return tgcalls::VideoCaptureInterface::Create(tgcalls::StaticThreads::getThreads(), std::string(),
                                                  false, std::make_shared<CameraContext>(camera));
}

} // namespace
} // namespace kg

struct kg_call {
    std::shared_ptr<kg::Screen> screen;
    std::shared_ptr<kg::Microphone> microphone;
    std::shared_ptr<kg::Ring> camera_ring;
    // Один на весь дзвінок, а не новий на кожне ввімкнення: InstanceV2ReferenceImpl тримає попередній
    // і після вимкнення, і два потоки читали б одне кільце.
    std::shared_ptr<tgcalls::VideoCaptureInterface> camera;
    std::unique_ptr<tgcalls::Instance> instance;
};

int kg_call_init(void) {
    // Без openssl.cnf: конфіг користувача може підвантажити в рушій чужий модуль.
    if (OPENSSL_init_ssl(OPENSSL_INIT_NO_LOAD_CONFIG, nullptr) != 1) return -1;
    tgcalls::Register<tgcalls::InstanceV2Impl>();
    tgcalls::Register<tgcalls::InstanceV2ReferenceImpl>();
    tgcalls::StaticThreads::getThreads();
    return 0;
}

const char *kg_call_versions(void) {
    static const std::string joined = [] {
        std::string result;
        for (const auto &version : tgcalls::Meta::Versions()) {
            if (!result.empty()) result += ',';
            result += version;
        }
        return result;
    }();
    return joined.c_str();
}

kg_call *kg_call_start(const kg_call_config *config) {
    using namespace tgcalls;

    std::shared_ptr<kg::Ring> microphone = kg::Ring::Attach(config->microphone_fd, kg::kAudioSlot);
    std::shared_ptr<kg::Ring> speaker = kg::Ring::Attach(config->speaker_fd, kg::kAudioSlot);
    std::shared_ptr<kg::Ring> screen = kg::Ring::Attach(config->screen_fd, kg::kVideoSlot);
    if (!microphone || !speaker || !screen) return nullptr;
    std::shared_ptr<kg::Ring> camera;
    if (config->camera_fd >= 0) {
        camera = kg::Ring::Attach(config->camera_fd, kg::kVideoSlot);
        if (!camera) return nullptr;
    }

    // Ключ стирається разом з останнім власником.
    using Key = std::array<uint8_t, EncryptionKey::kSize>;
    static_assert(EncryptionKey::kSize == KG_CALL_KEY_SIZE);
    const std::shared_ptr<Key> key(new Key, [](Key *value) {
        OPENSSL_cleanse(value->data(), value->size());
        delete value;
    });
    memcpy(key->data(), config->key, key->size());

    Descriptor descriptor{.version = kg::Text(config->version),
                          .encryptionKey = EncryptionKey(key, config->is_outgoing != 0)};
    // logPath і statsLogPath лишаються порожні: рушій не пише на диск нічого (інваріанти 1 і 8).
    descriptor.config.initializationTimeout = 30.;
    descriptor.config.receiveTimeout = 20.;
    descriptor.config.enableP2P = config->enable_p2p != 0;
    descriptor.config.enableAEC = true;
    descriptor.config.enableNS = true;
    descriptor.config.enableAGC = true;
    descriptor.config.enableVolumeControl = true;
    descriptor.config.maxApiLayer = Meta::MaxLayer();
    descriptor.config.customParameters = kg::Text(config->custom_parameters);
    for (size_t i = 0; i < config->server_count; ++i) {
        const kg_call_server &server = config->servers[i];
        if (!server.host || !kg::IsAddress(server.host)) return nullptr;
        descriptor.rtcServers.push_back({.id = server.id,
                                         .host = server.host,
                                         .port = server.port,
                                         .login = kg::Text(server.login),
                                         .password = kg::Text(server.password),
                                         .isTurn = server.is_turn != 0,
                                         .isTcp = server.is_tcp != 0});
    }

    descriptor.stateUpdated = [config = *config](State state) {
        config.on_state(config.context, static_cast<int>(state));
    };
    descriptor.signalingDataEmitted = [config = *config](const std::vector<uint8_t> &data) {
        config.on_signaling(config.context, data.data(), data.size());
    };
    descriptor.remoteMediaStateUpdated = [config = *config](AudioState audio, VideoState video) {
        config.on_remote_media(config.context, audio == AudioState::Active, video == VideoState::Active);
    };

    auto call = std::make_unique<kg_call>();
    call->microphone = std::make_shared<kg::Microphone>(microphone, config->microphone_on != 0);
    descriptor.createAudioDeviceModule = FakeAudioDeviceModule::Creator(
        std::make_shared<kg::Speaker>(speaker), call->microphone,
        {.samples_per_sec = kg::kAudioRate, .num_channels = 1});
    call->screen = std::make_shared<kg::Screen>(screen);
    call->camera_ring = camera;
    if (camera && config->camera_on) descriptor.videoCapture = call->camera = kg::Capture(camera);
    const std::string version = descriptor.version;
    call->instance = Meta::Create(version, std::move(descriptor));
    if (!call->instance) return nullptr;
    call->instance->setIncomingVideoOutput(call->screen);
    call->instance->setNetworkType(NetworkType::Ethernet);
    call->instance->setMuteMicrophone(config->microphone_on == 0);
    return call.release();
}

void kg_call_receive_signaling(kg_call *call, const uint8_t *data, size_t size) {
    call->instance->receiveSignalingData(std::vector<uint8_t>(data, data + size));
}

void kg_call_set_microphone(kg_call *call, int on) {
    call->microphone->Turn(on != 0);
    call->instance->setMuteMicrophone(on == 0);
}

void kg_call_set_camera(kg_call *call, int on) {
    if (!call->camera_ring) return;
    if (on) {
        if (!call->camera) call->camera = kg::Capture(call->camera_ring);
        call->camera->setState(tgcalls::VideoState::Active);
        call->instance->setVideoCapture(call->camera);
    } else if (call->camera) {
        // Саме setVideoCapture(nullptr): стан самої камери рушії співрозмовникові не передають.
        call->instance->setVideoCapture(nullptr);
        call->camera->setState(tgcalls::VideoState::Inactive);
    }
}

void kg_call_stop(kg_call *call) {
    // Потоки рушія спільні й живуть далі: після stop() він ще має завдання в черзі.
    auto stopped = std::make_shared<webrtc::Event>();
    call->instance->stop([stopped](const tgcalls::FinalState &) { stopped->Set(); });
    stopped->Wait(webrtc::TimeDelta::Seconds(2));
    call->instance.reset();
    call->camera.reset();
    // Деструктор tgcalls лише ставить руйнування в чергу потоку медіа; дочекатись його.
    tgcalls::StaticThreads::getMediaThread()->BlockingCall([] {});
    delete call;
}
