#include "clipboard.h"

#include <gtk/gtk.h>
#include <string.h>

namespace {

enum Target : guint { kText, kPicture, kHint };

// Скопійоване: текст або картинка (PNG).
struct Copied {
  guchar* bytes;
  gsize length;
};

void Get(GtkClipboard* clipboard, GtkSelectionData* data, guint target,
         gpointer user_data) {
  const Copied* copied = static_cast<const Copied*>(user_data);
  switch (target) {
    case kHint: {
      static const guchar kSecret[] = "secret";
      gtk_selection_data_set(data, gtk_selection_data_get_target(data), 8,
                             kSecret, sizeof(kSecret) - 1);
      break;
    }
    case kPicture:
      gtk_selection_data_set(data, gtk_selection_data_get_target(data), 8,
                             copied->bytes, static_cast<gint>(copied->length));
      break;
    default:
      gtk_selection_data_set_text(data,
                                  reinterpret_cast<const gchar*>(copied->bytes),
                                  static_cast<gint>(copied->length));
  }
}

void Clear(GtkClipboard* clipboard, gpointer user_data) {
  Copied* copied = static_cast<Copied*>(user_data);
  explicit_bzero(copied->bytes, copied->length);
  g_free(copied->bytes);
  g_free(copied);
}

// `gtk_clipboard_store` не кличемо: скопійоване зникає разом із процесом, тобто з блокуванням.
bool Copy(const void* bytes, gsize length, bool picture) {
  if (length >= G_MAXINT) {
    return false;
  }
  GtkTargetList* list = gtk_target_list_new(nullptr, 0);
  if (picture) {
    gtk_target_list_add(list, gdk_atom_intern_static_string("image/png"), 0,
                        kPicture);
  } else {
    gtk_target_list_add_text_targets(list, kText);
  }
  gtk_target_list_add(
      list, gdk_atom_intern_static_string("x-kde-passwordManagerHint"), 0,
      kHint);
  gint count = 0;
  GtkTargetEntry* targets = gtk_target_table_new_from_list(list, &count);
  Copied* copied = g_new(Copied, 1);
  // На байт більше: порожній текст — теж текст.
  copied->bytes = static_cast<guchar*>(g_malloc0(length + 1));
  memcpy(copied->bytes, bytes, length);
  copied->length = length;
  const bool done = gtk_clipboard_set_with_data(
      gtk_clipboard_get_default(gdk_display_get_default()), targets,
      static_cast<guint>(count), Get, Clear, copied);
  if (!done) {
    Clear(nullptr, copied);
  }
  gtk_target_table_free(targets, count);
  gtk_target_list_unref(list);
  return done;
}

void OnCall(FlMethodChannel* channel, FlMethodCall* call, gpointer) {
  const gchar* name = fl_method_call_get_name(call);
  FlValue* what = fl_method_call_get_args(call);
  const FlValueType type = fl_value_get_type(what);
  bool done = false;
  if (strcmp(name, "copy") == 0 && type == FL_VALUE_TYPE_STRING) {
    const gchar* text = fl_value_get_string(what);
    done = Copy(text, strlen(text), false);
  } else if (strcmp(name, "copyPicture") == 0 &&
             type == FL_VALUE_TYPE_UINT8_LIST) {
    done = Copy(fl_value_get_uint8_list(what), fl_value_get_length(what), true);
  }
  if (done) {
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
