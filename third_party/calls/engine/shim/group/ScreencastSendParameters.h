// Замість tgcalls/group/ScreencastSendParameters.h: каталогу group/ в нас немає (UPSTREAM.md).
//
// Параметри показу екрана з iOS. Рушій питає їх лише для захоплення екрана, якого в Kilogram
// немає; значення — межі камери, щоб помилка тут не дала безмежного бітрейту.
#pragma once

#include <string>
#include <vector>

namespace tgcalls {

constexpr bool kIosPrivateCallScreencast = false;
constexpr bool kPrivateCallScreenAsVideo = false;

struct ScreencastLayerParameters {
    int minBitrateBps = 0;
    int maxBitrateBps = 1000 * 1024;
    double scaleResolutionDownBy = 1.0;
    int maxFramerate = 30;
};

inline std::vector<ScreencastLayerParameters> iosScreencastLayerParameters(int, int = 0, int = 0) {
    return {ScreencastLayerParameters{}};
}

inline std::string iosScreencastH264ProfileLevelId(std::string const &profileLevelId) {
    return profileLevelId;
}

} // namespace tgcalls
