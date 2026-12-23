// Замість бібліотеки cisco/sframe (patches/tg_owt/0002-no-sframe.patch). WebRTC кличе ці класи лише
// коли застосунок сам вмикає SFrame, чого рушії 1:1 не роблять. Якщо колись увімкнуть — помилка, а
// не незашифрований кадр.
#include "modules/sframe/sframe_decryptor.h"
#include "modules/sframe/sframe_encryptor.h"

#include "api/make_ref_counted.h"

namespace sframe {
class Context {};
} // namespace sframe

namespace webrtc {

scoped_refptr<SframeEncryptor> SframeEncryptor::Create(SframeCipherSuite suite) {
    return make_ref_counted<SframeEncryptor>(suite);
}
SframeEncryptor::SframeEncryptor(SframeCipherSuite) {}
SframeEncryptor::~SframeEncryptor() = default;
RTCError SframeEncryptor::SetEncryptionKey(uint64_t, std::span<const uint8_t>) {
    return RTCError::UnsupportedOperation();
}
RTCErrorOr<size_t> SframeEncryptor::Encrypt(std::span<const uint8_t>, std::span<const uint8_t>,
                                            std::span<uint8_t>) {
    return RTCError::UnsupportedOperation();
}
size_t SframeEncryptor::GetMaxCiphertextByteSize(size_t frame_size) { return frame_size; }

scoped_refptr<SframeDecryptor> SframeDecryptor::Create(SframeCipherSuite suite) {
    return make_ref_counted<SframeDecryptor>(suite);
}
SframeDecryptor::SframeDecryptor(SframeCipherSuite) {}
SframeDecryptor::~SframeDecryptor() = default;
RTCError SframeDecryptor::AddDecryptionKey(uint64_t, std::span<const uint8_t>) {
    return RTCError::UnsupportedOperation();
}
RTCError SframeDecryptor::RemoveDecryptionKey(uint64_t) { return RTCError::UnsupportedOperation(); }
SframeDecryptResult SframeDecryptor::Decrypt(std::span<const uint8_t>, std::span<const uint8_t>,
                                             std::span<uint8_t>) {
    return SframeDecryptFailure::Syntax();
}
size_t SframeDecryptor::GetMaxPlaintextByteSize(size_t size) { return size; }

} // namespace webrtc
