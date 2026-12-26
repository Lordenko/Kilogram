#include "bridge_texture.h"

#include <dlfcn.h>
#include <string.h>
#include <sys/mman.h>

namespace {

// Функції мосту: `crates/kg-bridge/src/textures.rs`. Перший аргумент — чий це кадр.
using SizeFn = uint64_t (*)(uint32_t which);
using FreshFn = uint32_t (*)(uint32_t which);
using CopyFn = bool (*)(uint32_t which, uint8_t* out, size_t len);

constexpr uint32_t kOnce = 0;
constexpr const char* kChannels[] = {"kilogram/once", "kilogram/call/theirs",
                                     "kilogram/call/ours", "kilogram/round"};
// Рухомі стікери: `kilogram/sticker/<місце>`. Місць — `moving::PLACES`.
constexpr uint32_t kStickers = G_N_ELEMENTS(kChannels);
constexpr uint32_t kPlaces = 8;
// Відео: `kilogram/film/<місце>`. Місць — `kg_ipc::FILMS`.
constexpr uint32_t kFilms = kStickers + kPlaces;
constexpr uint32_t kFilmPlaces = 3;

constexpr size_t kPixelBytes = 4;
// Стільки разів розмір кадру дзвінка може змінитись між двома викликами, і це ще не порожній екран.
constexpr int kTries = 3;
// Замість кадру, якого вже немає: порожню `Texture` рушій лишив би з попереднім кадром.
constexpr uint8_t kBlack[kPixelBytes] = {0, 0, 0, 255};
// Стікер лежить на бульбашці, а відео — на своїй обкладинці: чорний квадрат блимав би, доки кадр не
// прийшов.
constexpr uint8_t kClear[kPixelBytes] = {0, 0, 0, 0};

}  // namespace

G_DECLARE_FINAL_TYPE(BridgeTexture, bridge_texture, KG, BRIDGE_TEXTURE,
                     FlPixelBufferTexture)

struct _BridgeTexture {
  FlPixelBufferTexture parent_instance;

  FlTextureRegistrar* registrar;
  uint32_t which;
  SizeFn size;
  FreshFn fresh;
  CopyFn copy;
  // Лише головний потік.
  GtkWidget* view;
  guint tick;
  uint32_t seen;
  bool registered;
  FlMethodCall* hiding;

  // Решта — під замком: малює потік растеризації.
  GMutex mutex;
  uint8_t* pixels;
  size_t len;
  bool hidden;
  bool blackened;
};

G_DEFINE_TYPE(BridgeTexture, bridge_texture, fl_pixel_buffer_texture_get_type())

namespace {

void Wipe(BridgeTexture* self) {
  if (self->pixels != nullptr) {
    explicit_bzero(self->pixels, self->len);
  }
}

void Drop(BridgeTexture* self) {
  Wipe(self);
  if (self->pixels != nullptr && self->which == kOnce) {
    munlock(self->pixels, self->len);
  }
  g_free(self->pixels);
  self->pixels = nullptr;
  self->len = 0;
}

// Буфер рівно на `len` байтів. Кадри дзвінка однакові за розміром, тож він лишається той самий.
bool Reserve(BridgeTexture* self, size_t len) {
  if (self->pixels != nullptr && self->len == len) {
    return true;
  }
  Drop(self);
  self->pixels = static_cast<uint8_t*>(g_try_malloc(len));
  if (self->pixels == nullptr) {
    return false;
  }
  self->len = len;
  if (self->which == kOnce) {
    // Не вийшло — ліміт замалий, а показати фото однаково треба (AUDIT.md D69).
    mlock(self->pixels, len);
  }
  return true;
}

// Забирає кадр у міст. `false` — кадру немає чи він став іншим між двома викликами.
bool Take(BridgeTexture* self, uint32_t* width, uint32_t* height) {
  const uint64_t size = self->size(self->which);
  const uint32_t w = static_cast<uint32_t>(size >> 32);
  const uint32_t h = static_cast<uint32_t>(size);
  size_t len = 0;
  if (w == 0 || h == 0 ||
      __builtin_mul_overflow(static_cast<size_t>(w), static_cast<size_t>(h),
                             &len) ||
      __builtin_mul_overflow(len, kPixelBytes, &len) || !Reserve(self, len)) {
    return false;
  }
  *width = w;
  *height = h;
  return self->copy(self->which, self->pixels, len);
}

// Чорне вже намальовано: `Texture` більше не потрібна. Виклик міг лишитись і від попереднього
// закриття: `blackened` каже, чи чорний кадр був саме після цього (AUDIT.md S75).
gboolean OnBlackened(gpointer data) {
  BridgeTexture* self = KG_BRIDGE_TEXTURE(data);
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
  BridgeTexture* self = KG_BRIDGE_TEXTURE(texture);
  g_mutex_lock(&self->mutex);
  bool taken = false;
  for (int i = 0; i < kTries && !taken && !self->hidden; i++) {
    taken = Take(self, width, height);
  }
  if (taken) {
    *out = self->pixels;
  } else {
    Drop(self);
    *out = self->which < kStickers ? kBlack : kClear;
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

// Кадри дзвінка, стікерів і відео приходять самі: малювати треба, коли є новий. Іде лише, поки вікно видно.
gboolean OnTick(GtkWidget* view, GdkFrameClock* clock, gpointer data) {
  BridgeTexture* self = KG_BRIDGE_TEXTURE(data);
  const uint32_t fresh = self->fresh(self->which);
  if (fresh != self->seen) {
    self->seen = fresh;
    fl_texture_registrar_mark_texture_frame_available(self->registrar,
                                                      FL_TEXTURE(self));
  }
  return G_SOURCE_CONTINUE;
}

void Show(BridgeTexture* self, FlMethodCall* call) {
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
    fl_method_call_respond_error(call, "texture", nullptr, nullptr, nullptr);
    return;
  }
  if (self->which != kOnce && self->tick == 0) {
    self->tick =
        gtk_widget_add_tick_callback(self->view, OnTick, self, nullptr);
  }
  fl_texture_registrar_mark_texture_frame_available(self->registrar,
                                                    FL_TEXTURE(self));
  g_autoptr(FlValue) id =
      fl_value_new_int(fl_texture_get_id(FL_TEXTURE(self)));
  fl_method_call_respond_success(call, id, nullptr);
}

// `blacken` — замалювати останній кадр чорним, перш ніж сховати: він одноразовий.
void Hide(BridgeTexture* self, FlMethodCall* call, bool blacken) {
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
  if (self->tick != 0) {
    gtk_widget_remove_tick_callback(self->view, self->tick);
    self->tick = 0;
  }
  if (!blacken) {
    fl_texture_registrar_unregister_texture(self->registrar, FL_TEXTURE(self));
    self->registered = false;
    fl_method_call_respond_success(call, nullptr, nullptr);
    return;
  }
  // Відповідь — з `OnBlackened`: доти Dart тримає `Texture` на екрані, інакше чорного ніхто б не
  // намалював, і фото лишилось би у відеопам'яті.
  self->hiding = FL_METHOD_CALL(g_object_ref(call));
  fl_texture_registrar_mark_texture_frame_available(self->registrar,
                                                    FL_TEXTURE(self));
}

// Міст уже завантажив Dart. Самому його тут не вантажити: удруге чи з іншого місця — це вже
// інша бібліотека, без кадру (інваріант 12).
void FindBridge(BridgeTexture* self) {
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
  self->size = reinterpret_cast<SizeFn>(dlsym(bridge, "kg_texture_size"));
  self->fresh = reinterpret_cast<FreshFn>(dlsym(bridge, "kg_texture_fresh"));
  self->copy = reinterpret_cast<CopyFn>(dlsym(bridge, "kg_texture_copy"));
}

void OnCall(FlMethodChannel* channel, FlMethodCall* call, gpointer data) {
  BridgeTexture* self = KG_BRIDGE_TEXTURE(data);
  const gchar* name = fl_method_call_get_name(call);
  if (strcmp(name, "hide") == 0) {
    Hide(self, call, self->which == kOnce);
    return;
  }
  if (strcmp(name, "blacken") == 0) {
    Hide(self, call, true);
    return;
  }
  const auto found = [self] {
    return self->size != nullptr && self->fresh != nullptr &&
           self->copy != nullptr;
  };
  if (!found()) {
    FindBridge(self);
  }
  if (strcmp(name, "show") == 0 && found()) {
    Show(self, call);
  } else {
    fl_method_call_respond_error(call, "texture", nullptr, nullptr, nullptr);
  }
}

}  // namespace

static void bridge_texture_class_init(BridgeTextureClass* klass) {
  FL_PIXEL_BUFFER_TEXTURE_CLASS(klass)->copy_pixels = CopyPixels;
}

static void bridge_texture_init(BridgeTexture* self) { g_mutex_init(&self->mutex); }

void RegisterBridgeTextures(FlBinaryMessenger* messenger,
                            FlTextureRegistrar* registrar, GtkWidget* view) {
  // Живуть разом із процесом, як і канали: зі смертю об'єкта рушій прибирав би текстуру з головного
  // потоку, де контексту GL немає.
  for (uint32_t which = 0; which < kFilms + kFilmPlaces; which++) {
    g_autofree gchar* name = nullptr;
    if (which < kStickers) {
      name = g_strdup(kChannels[which]);
    } else if (which < kFilms) {
      name = g_strdup_printf("kilogram/sticker/%u", which - kStickers);
    } else {
      name = g_strdup_printf("kilogram/film/%u", which - kFilms);
    }
    BridgeTexture* self =
        KG_BRIDGE_TEXTURE(g_object_new(bridge_texture_get_type(), nullptr));
    self->registrar = FL_TEXTURE_REGISTRAR(g_object_ref(registrar));
    self->which = which;
    self->view = view;
    g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
    FlMethodChannel* channel = fl_method_channel_new(
        messenger, name, FL_METHOD_CODEC(codec));
    fl_method_channel_set_method_call_handler(channel, OnCall, self, nullptr);
  }
}
