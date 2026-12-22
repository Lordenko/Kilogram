#include "once_texture.h"

#include <dlfcn.h>
#include <string.h>
#include <sys/mman.h>

namespace {

// Функції мосту: `crates/kg-bridge/src/once.rs`.
using SizeFn = uint64_t (*)();
using CopyFn = bool (*)(uint8_t* out, size_t len);

constexpr size_t kPixelBytes = 4;
// Замість фото, якого вже немає: порожню `Texture` рушій лишив би з попереднім кадром.
constexpr uint8_t kBlack[kPixelBytes] = {0, 0, 0, 255};

}  // namespace

G_DECLARE_FINAL_TYPE(OnceTexture, once_texture, KG, ONCE_TEXTURE,
                     FlPixelBufferTexture)

struct _OnceTexture {
  FlPixelBufferTexture parent_instance;

  FlTextureRegistrar* registrar;
  SizeFn size;
  CopyFn copy;
  // Лише головний потік.
  bool registered;
  FlMethodCall* hiding;

  // Решта — під замком: малює потік растеризації.
  GMutex mutex;
  uint8_t* pixels;
  size_t len;
  bool hidden;
  bool blackened;
};

G_DEFINE_TYPE(OnceTexture, once_texture, fl_pixel_buffer_texture_get_type())

namespace {

void Wipe(OnceTexture* self) {
  if (self->pixels != nullptr) {
    explicit_bzero(self->pixels, self->len);
  }
}

void Drop(OnceTexture* self) {
  Wipe(self);
  if (self->pixels != nullptr) {
    munlock(self->pixels, self->len);
  }
  g_free(self->pixels);
  self->pixels = nullptr;
  self->len = 0;
}

// Забирає кадр у міст. `false` — кадру немає чи він став іншим між двома викликами.
bool Take(OnceTexture* self, uint32_t* width, uint32_t* height) {
  const uint64_t size = self->size();
  const uint32_t w = static_cast<uint32_t>(size >> 32);
  const uint32_t h = static_cast<uint32_t>(size);
  size_t len = 0;
  if (w == 0 || h == 0 ||
      __builtin_mul_overflow(static_cast<size_t>(w), static_cast<size_t>(h),
                             &len) ||
      __builtin_mul_overflow(len, kPixelBytes, &len)) {
    return false;
  }
  self->pixels = static_cast<uint8_t*>(g_try_malloc(len));
  if (self->pixels == nullptr) {
    return false;
  }
  self->len = len;
  // Не вийшло — ліміт замалий, а показати фото однаково треба (AUDIT.md D69).
  mlock(self->pixels, len);
  *width = w;
  *height = h;
  return self->copy(self->pixels, len);
}

// Чорне вже намальовано: `Texture` більше не потрібна. Виклик міг лишитись і від попереднього
// закриття: `blackened` каже, чи чорний кадр був саме після цього (AUDIT.md S75).
gboolean OnBlackened(gpointer data) {
  OnceTexture* self = KG_ONCE_TEXTURE(data);
  g_mutex_lock(&self->mutex);
  const bool hidden = self->hidden && self->blackened;
  g_mutex_unlock(&self->mutex);
  // Поки черга дійшла сюди, могли відкрити наступне.
  if (hidden && self->registered) {
    fl_texture_registrar_unregister_texture(self->registrar,
                                            FL_TEXTURE(self));
    self->registered = false;
  }
  if (hidden && self->hiding != nullptr) {
    fl_method_call_respond_success(self->hiding, nullptr, nullptr);
    g_clear_object(&self->hiding);
  }
  return G_SOURCE_REMOVE;
}

// Кличе потік растеризації — щоразу, як кадр позначено новим. Буфер мусить дожити до кінця
// завантаження у відеокарту, тож звільняє його лише цей потік, уже під час наступного кадру.
gboolean CopyPixels(FlPixelBufferTexture* texture, const uint8_t** out,
                    uint32_t* width, uint32_t* height, GError** error) {
  OnceTexture* self = KG_ONCE_TEXTURE(texture);
  g_mutex_lock(&self->mutex);
  Drop(self);
  if (!self->hidden && Take(self, width, height)) {
    *out = self->pixels;
  } else {
    Drop(self);
    *out = kBlack;
    *width = 1;
    *height = 1;
  }
  const bool blackened = self->hidden && !self->blackened;
  if (blackened) {
    self->blackened = true;
  }
  g_mutex_unlock(&self->mutex);
  if (blackened) {
    g_idle_add(OnBlackened, self);
  }
  return TRUE;
}

void Show(OnceTexture* self, FlMethodCall* call) {
  if (self->hiding != nullptr) {
    fl_method_call_respond_success(self->hiding, nullptr, nullptr);
    g_clear_object(&self->hiding);
  }
  g_mutex_lock(&self->mutex);
  self->hidden = false;
  self->blackened = false;
  g_mutex_unlock(&self->mutex);
  if (!self->registered) {
    self->registered = fl_texture_registrar_register_texture(
        self->registrar, FL_TEXTURE(self));
  }
  if (!self->registered) {
    fl_method_call_respond_error(call, "once", nullptr, nullptr, nullptr);
    return;
  }
  fl_texture_registrar_mark_texture_frame_available(self->registrar,
                                                    FL_TEXTURE(self));
  g_autoptr(FlValue) id =
      fl_value_new_int(fl_texture_get_id(FL_TEXTURE(self)));
  fl_method_call_respond_success(call, id, nullptr);
}

void Hide(OnceTexture* self, FlMethodCall* call) {
  if (!self->registered || self->hiding != nullptr) {
    fl_method_call_respond_success(call, nullptr, nullptr);
    return;
  }
  g_mutex_lock(&self->mutex);
  self->hidden = true;
  // Не чекаючи на кадр: сховане вікно може не малюватись ще довго. Звільняти тут не можна —
  // буфер саме може йти у відеокарту.
  Wipe(self);
  g_mutex_unlock(&self->mutex);
  // Відповідь — з `OnBlackened`: доти Dart тримає `Texture` на екрані, інакше чорного ніхто б не
  // намалював, і фото лишилось би у відеопам'яті.
  self->hiding = FL_METHOD_CALL(g_object_ref(call));
  fl_texture_registrar_mark_texture_frame_available(self->registrar,
                                                    FL_TEXTURE(self));
}

// Міст уже завантажив Dart. Самому його тут не вантажити: удруге чи з іншого місця — це вже
// інша бібліотека, без кадру (інваріант 12).
void FindBridge(OnceTexture* self) {
  g_autofree gchar* exe = g_file_read_link("/proc/self/exe", nullptr);
  if (exe == nullptr) {
    return;
  }
  g_autofree gchar* dir = g_path_get_dirname(exe);
  g_autofree gchar* path =
      g_build_filename(dir, "lib", "libkg_bridge.so", nullptr);
  void* bridge = dlopen(path, RTLD_NOW | RTLD_NOLOAD);
  if (bridge == nullptr) {
    return;
  }
  self->size = reinterpret_cast<SizeFn>(dlsym(bridge, "kg_once_size"));
  self->copy = reinterpret_cast<CopyFn>(dlsym(bridge, "kg_once_copy"));
}

void OnCall(FlMethodChannel* channel, FlMethodCall* call, gpointer data) {
  OnceTexture* self = KG_ONCE_TEXTURE(data);
  const gchar* name = fl_method_call_get_name(call);
  if (strcmp(name, "hide") == 0) {
    Hide(self, call);
    return;
  }
  if (self->size == nullptr || self->copy == nullptr) {
    FindBridge(self);
  }
  if (strcmp(name, "show") == 0 && self->size != nullptr &&
      self->copy != nullptr) {
    Show(self, call);
  } else {
    fl_method_call_respond_error(call, "once", nullptr, nullptr, nullptr);
  }
}

}  // namespace

static void once_texture_class_init(OnceTextureClass* klass) {
  FL_PIXEL_BUFFER_TEXTURE_CLASS(klass)->copy_pixels = CopyPixels;
}

static void once_texture_init(OnceTexture* self) { g_mutex_init(&self->mutex); }

void RegisterOnceTexture(FlBinaryMessenger* messenger,
                         FlTextureRegistrar* registrar) {
  // Одна на процес і живе разом із ним, як і канал: зі смертю об'єкта рушій прибирав би текстуру
  // з головного потоку, де контексту GL немає.
  OnceTexture* self =
      KG_ONCE_TEXTURE(g_object_new(once_texture_get_type(), nullptr));
  self->registrar = FL_TEXTURE_REGISTRAR(g_object_ref(registrar));
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  FlMethodChannel* channel = fl_method_channel_new(messenger, "kilogram/once",
                                                   FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel, OnCall, self, nullptr);
}
