#ifndef RUNNER_ONCE_TEXTURE_H_
#define RUNNER_ONCE_TEXTURE_H_

#include <flutter_linux/flutter_linux.h>

// Одноразове фото (інваріант 15): пікселі йдуть із бібліотеки мосту просто у відеокарту й не
// потрапляють у купу Dart, де їх ніхто не стирає. Канал `kilogram/once`: `show` віддає номер
// `Texture`, `hide` відповідає, коли фото вже замальовано.
void RegisterOnceTexture(FlBinaryMessenger* messenger,
                         FlTextureRegistrar* registrar);

#endif  // RUNNER_ONCE_TEXTURE_H_
