#include "my_application.h"

#include <flutter_linux/flutter_linux.h>

#include "bridge_texture.h"
#include "clipboard.h"
#include "flutter/generated_plugin_registrant.h"
#include "full_screen.h"
#include "process_guard.h"

struct _MyApplication {
  GtkApplication parent_instance;
  int ipc_fd;
};

G_DEFINE_TYPE(MyApplication, my_application, GTK_TYPE_APPLICATION)

// Вікно показується з першим кадром Flutter, а не порожнім.
static void first_frame_cb(MyApplication* self, FlView* view) {
  gtk_widget_show(gtk_widget_get_toplevel(GTK_WIDGET(view)));
}

// Implements GApplication::activate.
static void my_application_activate(GApplication* application) {
  MyApplication* self = MY_APPLICATION(application);

  // Вибір файла в GTK пише шляхи відкритим у ~/.local/share/recently-used.xbel (AUDIT.md D29,
  // інваріанти 1 і 18).
  g_object_set(gtk_settings_get_default(), "gtk-recent-files-enabled", FALSE,
               nullptr);

  GtkWindow* window =
      GTK_WINDOW(gtk_application_window_new(GTK_APPLICATION(application)));
  gtk_window_set_default_size(window, 1280, 720);
  gtk_window_set_title(window, "Kilogram");

  g_autoptr(FlDartProject) project = fl_dart_project_new();
  if (self->ipc_fd != kNoIpcFd) {
    g_autofree gchar* ipc_fd =
        g_strdup_printf("--kg-ipc-fd=%d", self->ipc_fd);
    gchar* arguments[] = {ipc_fd, nullptr};
    fl_dart_project_set_dart_entrypoint_arguments(project, arguments);
  }

  FlView* view = fl_view_new(project);
  gtk_widget_show(GTK_WIDGET(view));
  gtk_container_add(GTK_CONTAINER(window), GTK_WIDGET(view));

  // Без realize рушій не почне малювати, і першого кадру не буде.
  g_signal_connect_swapped(view, "first-frame", G_CALLBACK(first_frame_cb),
                           self);
  gtk_widget_realize(GTK_WIDGET(view));

  fl_register_plugins(FL_PLUGIN_REGISTRY(view));
  FlEngine* engine = fl_view_get_engine(view);
  FlBinaryMessenger* messenger = fl_engine_get_binary_messenger(engine);
  RegisterClipboard(messenger);
  RegisterFullScreen(messenger, window);
  RegisterBridgeTextures(messenger, fl_engine_get_texture_registrar(engine),
                         GTK_WIDGET(view));

  gtk_widget_grab_focus(GTK_WIDGET(view));
}

static void my_application_class_init(MyApplicationClass* klass) {
  G_APPLICATION_CLASS(klass)->activate = my_application_activate;
}

static void my_application_init(MyApplication* self) {}

MyApplication* my_application_new(int ipc_fd) {
  // Звідси Wayland бере app_id вікна.
  g_set_prgname(APPLICATION_ID);

  // NON_UNIQUE: імені на сесійній шині не займає й іншого екземпляра не шукає. До самої шини
  // GLib під'єднується за будь-яких прапорців; без зчитувача екрана її немає — ядро дає мертву
  // адресу (AUDIT.md D29).
  MyApplication* self = MY_APPLICATION(g_object_new(
      my_application_get_type(), "application-id", APPLICATION_ID, "flags",
      G_APPLICATION_NON_UNIQUE, nullptr));
  self->ipc_fd = ipc_fd;
  return self;
}
