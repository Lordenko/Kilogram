#include "my_application.h"

// Загартування процесу (app/linux/runner/process_guard.h) тут немає навмисно: даних користувача
// прототип не бачить, а замір читає власний /proc/self.
int main(int argc, char** argv) {
  g_autoptr(MyApplication) app = my_application_new(argv + 1);
  // Аргументи — для Dart, а не для GTK.
  return g_application_run(G_APPLICATION(app), 0, nullptr);
}
