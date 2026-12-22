#include "my_application.h"
#include "process_guard.h"

int main() {
  // До GTK: доти процес можна трасувати, а його бібліотеки вже запускали б потоки й читали б
  // середовище.
  HardenProcess();
  const int ipc_fd = TakeIpcFd();

  g_autoptr(MyApplication) app = my_application_new(ipc_fd);
  // Аргументів командного рядка не бере ні GTK (`--gtk-module` завантажив би чужий код), ні
  // Dart: єдиний аргумент Dart складає сам runner.
  return g_application_run(G_APPLICATION(app), 0, nullptr);
}
