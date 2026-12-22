#include "clipboard.h"

#include <gtk/gtk.h>
#include <string.h>

namespace {

enum Target : guint { kText, kHint };

void Get(GtkClipboard* clipboard, GtkSelectionData* data, guint target,
         gpointer text) {
  if (target == kHint) {
    static const guchar kSecret[] = "secret";
    gtk_selection_data_set(data, gtk_selection_data_get_target(data), 8,
                           kSecret, sizeof(kSecret) - 1);
  } else {
    gtk_selection_data_set_text(data, static_cast<const gchar*>(text), -1);
  }
}

void Clear(GtkClipboard* clipboard, gpointer text) {
  explicit_bzero(text, strlen(static_cast<gchar*>(text)));
  g_free(text);
}

// `gtk_clipboard_store` не кличемо: скопійоване зникає разом із процесом, тобто з блокуванням.
bool Copy(const gchar* text) {
  GtkTargetList* list = gtk_target_list_new(nullptr, 0);
  gtk_target_list_add_text_targets(list, kText);
  gtk_target_list_add(
      list, gdk_atom_intern_static_string("x-kde-passwordManagerHint"), 0,
      kHint);
  gint count = 0;
  GtkTargetEntry* targets = gtk_target_table_new_from_list(list, &count);
  gchar* copy = g_strdup(text);
  const bool done = gtk_clipboard_set_with_data(
      gtk_clipboard_get_default(gdk_display_get_default()), targets,
      static_cast<guint>(count), Get, Clear, copy);
  if (!done) {
    Clear(nullptr, copy);
  }
  gtk_target_table_free(targets, count);
  gtk_target_list_unref(list);
  return done;
}

void OnCall(FlMethodChannel* channel, FlMethodCall* call, gpointer) {
  FlValue* text = fl_method_call_get_args(call);
  const bool copies = strcmp(fl_method_call_get_name(call), "copy") == 0 &&
                      fl_value_get_type(text) == FL_VALUE_TYPE_STRING;
  if (copies && Copy(fl_value_get_string(text))) {
    fl_method_call_respond_success(call, nullptr, nullptr);
  } else {
    fl_method_call_respond_error(call, "clipboard", nullptr, nullptr, nullptr);
  }
}

}  // namespace

void RegisterClipboard(FlBinaryMessenger* messenger) {
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  // Канал живе, доки живий процес: вікно в нього одне.
  FlMethodChannel* channel = fl_method_channel_new(
      messenger, "kilogram/clipboard", FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel, OnCall, nullptr, nullptr);
}
