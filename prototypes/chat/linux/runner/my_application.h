#ifndef FLUTTER_MY_APPLICATION_H_
#define FLUTTER_MY_APPLICATION_H_

#include <gtk/gtk.h>

G_DECLARE_FINAL_TYPE(MyApplication,
                     my_application,
                     MY,
                     APPLICATION,
                     GtkApplication)

// `arguments` — список до nullptr, який отримає Dart; мусить пережити застосунок.
MyApplication* my_application_new(char** arguments);

#endif  // FLUTTER_MY_APPLICATION_H_
