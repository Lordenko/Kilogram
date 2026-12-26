#include "full_screen.h"

#include <gtk/gtk.h>
#include <string.h>

namespace {

constexpr char kFullScreen[] = "fullscreen";

void OnCall(FlMethodChannel* channel, FlMethodCall* call, gpointer window) {
  FlValue* on = fl_method_call_get_args(call);
  if (strcmp(fl_method_call_get_name(call), kFullScreen) != 0 ||
      fl_value_get_type(on) != FL_VALUE_TYPE_BOOL) {
    fl_method_call_respond_not_implemented(call, nullptr);
    return;
  }
  if (fl_value_get_bool(on)) {
    gtk_window_fullscreen(GTK_WINDOW(window));
  } else {
    gtk_window_unfullscreen(GTK_WINDOW(window));
  }
  fl_method_call_respond_success(call, nullptr, nullptr);
}

gboolean OnState(GtkWidget*, GdkEventWindowState* event, gpointer channel) {
  if (event->changed_mask & GDK_WINDOW_STATE_FULLSCREEN) {
    g_autoptr(FlValue) on = fl_value_new_bool(
        (event->new_window_state & GDK_WINDOW_STATE_FULLSCREEN) != 0);
    fl_method_channel_invoke_method(FL_METHOD_CHANNEL(channel), kFullScreen,
                                    on, nullptr, nullptr, nullptr);
  }
  return GDK_EVENT_PROPAGATE;
}

}  // namespace

void RegisterFullScreen(FlBinaryMessenger* messenger, GtkWindow* window) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  // Канал живе, доки живий процес: вікно в нього одне.
  FlMethodChannel* channel = fl_method_channel_new(messenger, "kilogram/window",
                                                   FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel, OnCall, window, nullptr);
  g_signal_connect(window, "window-state-event", G_CALLBACK(OnState), channel);
}
