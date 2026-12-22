#ifndef FLUTTER_MY_APPLICATION_H_
#define FLUTTER_MY_APPLICATION_H_

#include <gtk/gtk.h>

G_DECLARE_FINAL_TYPE(MyApplication,
                     my_application,
                     MY,
                     APPLICATION,
                     GtkApplication)

// `ipc_fd` — дескриптор ядра для Dart або `kNoIpcFd` (process_guard.h).
MyApplication* my_application_new(int ipc_fd);

#endif  // FLUTTER_MY_APPLICATION_H_
