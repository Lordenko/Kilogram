#ifndef RUNNER_BRIDGE_TEXTURE_H_
#define RUNNER_BRIDGE_TEXTURE_H_

#include <flutter_linux/flutter_linux.h>

// Кадри, які не потрапляють у купу Dart: пікселі йдуть із бібліотеки мосту просто у відеокарту.
// Кожен — на своєму каналі: `kilogram/once` — одноразове фото (інваріант 15), `kilogram/call/theirs`
// і `kilogram/call/ours` — співрозмовник і своя камера, `kilogram/round` — камера, що пише кружечок,
// `kilogram/sticker/<0–7>` — рухомі стікери. `show` віддає номер `Texture`; `hide` для фото відповідає, коли його вже замальовано, а
// для решти — одразу.
void RegisterBridgeTextures(FlBinaryMessenger* messenger,
                            FlTextureRegistrar* registrar, GtkWidget* view);

#endif  // RUNNER_BRIDGE_TEXTURE_H_
