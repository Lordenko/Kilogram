/* Інтерфейс libkilogram_calls.so. Лише C: класи tgcalls і WebRTC стабільного ABI не мають, а
 * бібліотеку під LGPL користувач має право замінити своєю збіркою. */
#ifndef KG_CALL_H
#define KG_CALL_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define KG_CALL_API __attribute__((visibility("default")))
#define KG_CALL_KEY_SIZE 256

typedef struct kg_call kg_call;

/* Реле чи STUN. host — лише IP: запит DNS видав би дзвінок сторонньому серверу. */
typedef struct {
    const char *host;
    const char *login;
    const char *password;
    uint16_t port;
    uint8_t id;
    uint8_t is_turn;
    uint8_t is_tcp;
} kg_call_server;

/* Стан з'єднання; значення — tgcalls::State. */
enum {
    KG_CALL_WAIT_INIT = 0,
    KG_CALL_WAIT_INIT_ACK = 1,
    KG_CALL_ESTABLISHED = 2,
    KG_CALL_FAILED = 3,
    KG_CALL_RECONNECTING = 4,
};

typedef struct {
    const char *version; /* версія протоколу, яку вибрав сервер */
    const uint8_t *key;  /* KG_CALL_KEY_SIZE байтів; копіюється */
    const char *custom_parameters; /* JSON від сервера, може бути порожнім */
    const kg_call_server *servers;
    size_t server_count;
    uint8_t is_outgoing;
    uint8_t enable_p2p;
    /* Чи ввімкнені на початку; далі — kg_call_set_microphone і kg_call_set_camera. */
    uint8_t microphone_on;
    uint8_t camera_on;
    /* Кільця (engine/ring.h). camera_fd = -1 — камери в цьому дзвінку не буде. Дескриптори
     * лишаються викликачеві. */
    int microphone_fd;
    int speaker_fd;
    int camera_fd;
    int screen_fd;
    /* Кличуть потоки рушія; після kg_call_stop — уже ні. */
    void *context;
    void (*on_signaling)(void *context, const uint8_t *data, size_t size);
    void (*on_state)(void *context, int state);
    /* Співрозмовник увімкнув чи вимкнув мікрофон або камеру (показ екрана — теж камера). */
    void (*on_remote_media)(void *context, int microphone_on, int camera_on);
} kg_call_config;

/* Усе, що рушій робить до першого дзвінка: OpenSSL без файла конфігу, потоки. Кличуть раз, до
 * обмеження syscalls. 0 — вийшло. */
KG_CALL_API int kg_call_init(void);

/* Версії протоколу через кому, статичний рядок. */
KG_CALL_API const char *kg_call_versions(void);

/* NULL — невідома версія, непридатне кільце чи адреса сервера. */
KG_CALL_API kg_call *kg_call_start(const kg_call_config *config);

/* Сигнальне повідомлення співрозмовника (updatePhoneCallSignalingData). */
KG_CALL_API void kg_call_receive_signaling(kg_call *call, const uint8_t *data, size_t size);

/* Вимкнене не йде в мережу, і співрозмовник бачить, що воно вимкнене. Кільце вимкненого рушій
 * може не читати, а при ввімкненні викидає все, що там назбиралось. Без кільця камери
 * kg_call_set_camera не робить нічого. */
KG_CALL_API void kg_call_set_microphone(kg_call *call, int on);
KG_CALL_API void kg_call_set_camera(kg_call *call, int on);

/* Завершує дзвінок і звільняє його. */
KG_CALL_API void kg_call_stop(kg_call *call);

#ifdef __cplusplus
}
#endif

#endif
