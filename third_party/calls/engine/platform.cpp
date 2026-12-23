#include "platform.h"

#include <atomic>
#include <cstring>
#include <thread>
#include <utility>

#include "VideoCaptureInterface.h"
#include "VideoCapturerInterface.h"
#include "absl/strings/match.h"
#include "api/make_ref_counted.h"
#include "api/video/adapted_video_track_source.h"
#include "api/video/i420_buffer.h"
#include "api/video/video_frame.h"
#include "api/video_codecs/video_decoder_factory_template.h"
#include "api/video_codecs/video_decoder_factory_template_libvpx_vp8_adapter.h"
#include "api/video_codecs/video_encoder_factory_template.h"
#include "api/video_codecs/video_encoder_factory_template_libvpx_vp8_adapter.h"
#include "media/base/media_constants.h"
#include "platform/PlatformInterface.h"
#include "rtc_base/time_utils.h"

namespace kg {
namespace {

// Джерело кадрів для WebRTC. Через адаптер: коли каналу чи процесору бракує, кодер просить менші
// кадри, і зменшувати їх мусить саме джерело.
class CameraSource : public webrtc::AdaptedVideoTrackSource {
public:
    void Push(const webrtc::scoped_refptr<webrtc::I420Buffer> &buffer, webrtc::VideoRotation rotation) {
        const int64_t now = webrtc::TimeMicros();
        int width = 0, height = 0, crop_width = 0, crop_height = 0, crop_x = 0, crop_y = 0;
        if (!AdaptFrame(buffer->width(), buffer->height(), now, &width, &height, &crop_width,
                        &crop_height, &crop_x, &crop_y)) {
            return;
        }
        auto frame = buffer;
        if (width != buffer->width() || height != buffer->height()) {
            frame = webrtc::I420Buffer::Create(width, height);
            frame->CropAndScaleFrom(*buffer, crop_x, crop_y, crop_width, crop_height);
        }
        OnFrame(webrtc::VideoFrame::Builder()
                    .set_video_frame_buffer(frame)
                    .set_rotation(rotation)
                    .set_timestamp_us(now)
                    .build());
    }

    void LimitFps(int fps) {
        video_adapter()->OnOutputFormatRequest(std::nullopt, static_cast<int>(kVideoPixels), fps);
    }

    SourceState state() const override { return kLive; }
    bool remote() const override { return false; }
    bool is_screencast() const override { return false; }
    std::optional<bool> needs_denoising() const override { return false; }
};

// Читає кадри з кільця, доки захоплення ввімкнене.
class RingCapturer final : public tgcalls::VideoCapturerInterface {
public:
    RingCapturer(webrtc::scoped_refptr<CameraSource> source, std::shared_ptr<Ring> ring,
                 std::function<void(tgcalls::VideoState)> state_updated,
                 std::function<void(tgcalls::PlatformCaptureInfo)> info_updated)
    : source_(std::move(source)), ring_(std::move(ring)), state_updated_(std::move(state_updated)),
      info_updated_(std::move(info_updated)) {}
    ~RingCapturer() override { Stop(); }

    void setState(tgcalls::VideoState state) override {
        if (state == tgcalls::VideoState::Active) {
            // tgcalls застосовує обмеження кадрів лише у відповідь на це повідомлення.
            if (info_updated_) info_updated_({});
            if (!running_.exchange(true)) thread_ = std::thread([this] { Run(); });
        } else {
            Stop();
        }
        if (state_updated_) state_updated_(state);
    }
    void setPreferredCaptureAspectRatio(float) override {}
    // Попередній перегляд малює UI з того самого кільця, рушій тут зайвий.
    void setUncroppedOutput(std::shared_ptr<webrtc::VideoSinkInterface<webrtc::VideoFrame>>) override {}
    int getRotation() override { return 0; }

private:
    void Stop() {
        running_ = false;
        if (thread_.joinable()) thread_.join();
    }

    void Run() {
        // Кадри, що чекали з минулого ввімкнення, — уже минуле: їх показувати не можна.
        ring_->Drop();
        while (running_) {
            ring_->WaitAvailable(100);
            webrtc::scoped_refptr<webrtc::I420Buffer> buffer;
            uint32_t rotation = 0;
            ring_->Pop([&](std::span<const uint8_t> slot) {
                VideoSlot header;
                memcpy(&header, slot.data(), sizeof header);
                // Межі сторін — до множення: інакше добуток міг би переповнитись.
                if (header.width == 0 || header.height == 0 || header.width > kVideoPixels ||
                    header.height > kVideoPixels / header.width ||
                    I420Size(header.width, header.height) > slot.size() - sizeof header) {
                    return;
                }
                const int width = static_cast<int>(header.width);
                const int height = static_cast<int>(header.height);
                const int chroma = (width + 1) / 2;
                const uint8_t *y = slot.data() + sizeof header;
                const uint8_t *u = y + size_t{header.width} * header.height;
                const uint8_t *v = u + size_t(chroma) * ((height + 1) / 2);
                buffer = webrtc::I420Buffer::Copy(width, height, y, width, u, chroma, v, chroma);
                rotation = header.rotation;
            });
            if (buffer) source_->Push(buffer, Rotation(rotation));
        }
    }

    static webrtc::VideoRotation Rotation(uint32_t degrees) {
        switch (degrees) {
            case 90: return webrtc::kVideoRotation_90;
            case 180: return webrtc::kVideoRotation_180;
            case 270: return webrtc::kVideoRotation_270;
            default: return webrtc::kVideoRotation_0;
        }
    }

    const webrtc::scoped_refptr<CameraSource> source_;
    const std::shared_ptr<Ring> ring_;
    const std::function<void(tgcalls::VideoState)> state_updated_;
    const std::function<void(tgcalls::PlatformCaptureInfo)> info_updated_;
    std::atomic<bool> running_{false};
    std::thread thread_;
};

class Platform final : public tgcalls::PlatformInterface {
public:
    std::unique_ptr<webrtc::VideoEncoderFactory> makeVideoEncoderFactory(bool, bool) override {
        return std::make_unique<
            webrtc::VideoEncoderFactoryTemplate<webrtc::LibvpxVp8EncoderTemplateAdapter>>();
    }
    std::unique_ptr<webrtc::VideoDecoderFactory> makeVideoDecoderFactory() override {
        return std::make_unique<
            webrtc::VideoDecoderFactoryTemplate<webrtc::LibvpxVp8DecoderTemplateAdapter>>();
    }
    bool supportsEncoding(const std::string &codec) override {
        return absl::EqualsIgnoreCase(codec, webrtc::kVp8CodecName);
    }
    webrtc::scoped_refptr<webrtc::VideoTrackSourceInterface> makeVideoSource(webrtc::Thread *,
                                                                           webrtc::Thread *) override {
        return webrtc::make_ref_counted<CameraSource>();
    }
    void adaptVideoSource(webrtc::scoped_refptr<webrtc::VideoTrackSourceInterface> source, int, int,
                          int fps) override {
        // Ширину й висоту не застосовуємо: tgcalls вирівнював би кадр камери під 16:9 обрізанням.
        if (source) static_cast<CameraSource *>(source.get())->LimitFps(fps);
    }
    std::unique_ptr<tgcalls::VideoCapturerInterface> makeVideoCapturer(
        webrtc::scoped_refptr<webrtc::VideoTrackSourceInterface> source, std::string,
        std::function<void(tgcalls::VideoState)> state_updated,
        std::function<void(tgcalls::PlatformCaptureInfo)> info_updated,
        std::shared_ptr<tgcalls::PlatformContext> context, std::pair<int, int> &resolution) override {
        const auto camera = std::dynamic_pointer_cast<CameraContext>(context);
        if (!source || !camera || !camera->camera) return nullptr;
        resolution = {1280, 720};
        return std::make_unique<RingCapturer>(
            webrtc::scoped_refptr<CameraSource>(static_cast<CameraSource *>(source.get())),
            camera->camera, std::move(state_updated), std::move(info_updated));
    }
};

} // namespace
} // namespace kg

std::unique_ptr<tgcalls::PlatformInterface> tgcalls::CreatePlatformInterface() {
    return std::make_unique<kg::Platform>();
}
