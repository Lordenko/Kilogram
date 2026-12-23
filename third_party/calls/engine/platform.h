// Наш PlatformInterface для tgcalls: камера — кільце, кодек відео — лише VP8.
#pragma once

#include <memory>

#include "PlatformContext.h"
#include "ring.h"

namespace kg {

// Несе кільце камери крізь VideoCaptureInterface::Create до makeVideoCapturer.
class CameraContext final : public tgcalls::PlatformContext {
public:
    explicit CameraContext(std::shared_ptr<Ring> camera) : camera(std::move(camera)) {}
    const std::shared_ptr<Ring> camera;
};

} // namespace kg
