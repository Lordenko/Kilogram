#ifndef RUNNER_FULL_SCREEN_H_
#define RUNNER_FULL_SCREEN_H_

#include <flutter_linux/flutter_linux.h>

// Канал `kilogram/window`: розгорнути вікно на весь екран і згорнути. Коли це зробила сама людина
// через композитор, каже назад тим самим каналом.
void RegisterFullScreen(FlBinaryMessenger* messenger, GtkWindow* window);

#endif  // RUNNER_FULL_SCREEN_H_
