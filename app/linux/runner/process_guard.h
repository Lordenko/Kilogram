#ifndef RUNNER_PROCESS_GUARD_H_
#define RUNNER_PROCESS_GUARD_H_

// Контракт безпеки UI-процесу (ARCHITECTURE.md §1.5, AUDIT.md D30; інваріанти 3 і 17): те, що
// `execve` скидає і чого ядро не може поставити за нас. Кличеться з `main` до GTK і Flutter.

// Коди виходу: єдине, що ядро дізнається про відмову, — тексту немає (інваріант 8).
constexpr int kExitBadIpcFd = 64;
constexpr int kExitNotHardened = 71;
constexpr int kExitTraced = 77;

// Дескриптора ядро не дало.
constexpr int kNoIpcFd = -1;

// Забороняє дампи й чуже приєднання до процесу. Не вийшло або в release процес уже хтось
// трасує — завершує процес.
void HardenProcess();

// Забирає номер дескриптора IPC із `KG_IPC_FD`: ставить `FD_CLOEXEC` і прибирає змінну, щоб
// запущений з UI браузер не успадкував ні сокета, ні його номера. Недійсний номер — завершує
// процес у будь-якій збірці; відсутній — `kNoIpcFd` у збірці розробника, а в release — вихід.
int TakeIpcFd();

#endif  // RUNNER_PROCESS_GUARD_H_
