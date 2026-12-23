// Замість tgcalls/group/GroupExternalAudio.h: каталогу group/ в нас немає (UPSTREAM.md).
//
// В оригіналі — підмішування звуку застосунку до мікрофона під час показу екрана. Показу екрана в
// Kilogram немає, тож зразки відкидаються, а обробник пропускає звук як є.
#pragma once

#include <cstdint>
#include <string>
#include <vector>

#include "api/audio/audio_processing.h"
#include "rtc_base/synchronization/mutex.h"

namespace tgcalls {

inline void addOneToOneExternalAudioSamples(std::vector<float> &, webrtc::Mutex &,
                                            std::vector<uint8_t> const &, bool) {}

class AudioInjectionPostProcessor final : public webrtc::CustomProcessing {
public:
    AudioInjectionPostProcessor(std::vector<float> *, webrtc::Mutex *) {}

private:
    void Initialize(int, int) override {}
    void Process(webrtc::AudioBuffer *) override {}
    std::string ToString() const override { return {}; }
    void SetRuntimeSetting(webrtc::AudioProcessing::RuntimeSetting) override {}
};

} // namespace tgcalls
