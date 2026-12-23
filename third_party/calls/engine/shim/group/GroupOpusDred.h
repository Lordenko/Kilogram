// Замість tgcalls/group/GroupOpusDred.h: каталогу group/ в нас немає (UPSTREAM.md).
//
// DRED вимкнено: йому потрібні ваги нейромережі libopus. Далі — те, що оригінал робить без них:
// звичайні фабрики Opus і порожні field trials.
#pragma once

#include <cstdint>
#include <memory>
#include <string>
#include <vector>

#include "absl/strings/string_view.h"
#include "api/audio_codecs/audio_decoder_factory_template.h"
#include "api/audio_codecs/audio_encoder_factory_template.h"
#include "api/audio_codecs/opus/audio_decoder_opus.h"
#include "api/audio_codecs/opus/audio_encoder_opus.h"
#include "api/field_trials_view.h"
#include "api/scoped_refptr.h"

namespace tgcalls {

using GroupOpusDnnWeights = std::shared_ptr<const std::vector<uint8_t>>;

constexpr int kP2PDredMinBitrateBps = 48000;
constexpr int kP2PDredMaxBitrateBps = 64000;

inline bool p2pOpusDredEnabled(bool, const GroupOpusDnnWeights &) { return false; }

inline std::string p2pOpusDredDescription(bool, const GroupOpusDnnWeights &) {
    return "off (not in this build)";
}

inline webrtc::scoped_refptr<webrtc::AudioEncoderFactory> CreateP2PAudioEncoderFactory(
    bool, const GroupOpusDnnWeights &) {
    return webrtc::CreateAudioEncoderFactory<webrtc::AudioEncoderOpus>();
}

inline webrtc::scoped_refptr<webrtc::AudioDecoderFactory> CreateGroupAudioDecoderFactory(
    const GroupOpusDnnWeights &, bool) {
    return webrtc::CreateAudioDecoderFactory<webrtc::AudioDecoderOpus>();
}

class EmptyFieldTrials final : public webrtc::FieldTrialsView {
public:
    std::string Lookup(absl::string_view) const override { return {}; }
    // Environment копіює field trials; базова реалізація завершує процес.
    std::unique_ptr<webrtc::FieldTrialsView> CreateCopy() const override {
        return std::make_unique<EmptyFieldTrials>();
    }
};

inline std::unique_ptr<webrtc::FieldTrialsView> CreateP2PFieldTrials(bool) {
    return std::make_unique<EmptyFieldTrials>();
}

} // namespace tgcalls
