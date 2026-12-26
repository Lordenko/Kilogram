#ifndef RUNNER_CLIPBOARD_H_
#define RUNNER_CLIPBOARD_H_

#include <flutter_linux/flutter_linux.h>

// Копіювання з позначкою, яку Flutter поставити не вміє: побачивши її, менеджер буфера обміну не
// пише ні тексту, ні картинки в історію на диску (SECURITY.md, «Витоки через ОС»; інваріант 7).
void RegisterClipboard(FlBinaryMessenger* messenger);

#endif  // RUNNER_CLIPBOARD_H_
