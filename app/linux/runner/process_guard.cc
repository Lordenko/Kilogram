#include "process_guard.h"

#include <fcntl.h>
#include <sys/prctl.h>
#include <sys/resource.h>
#include <sys/stat.h>
#include <unistd.h>

#include <climits>
#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace {

constexpr char kIpcFdEnv[] = "KG_IPC_FD";

// `_exit`, а не `exit`: до GTK обробників ще немає, а чужих із завантажених бібліотек не треба.
[[noreturn]] void Refuse(int code) {
  _exit(code);
}

#ifndef KG_DEV_BUILD
// Лише рядок «TracerPid: 0» — «ніхто»; нечитабельний чи незнайомий `status` — відмова.
bool IsUntraced() {
  FILE* status = fopen("/proc/self/status", "re");
  if (status == nullptr) {
    return false;
  }
  bool untraced = false;
  char line[256];
  while (fgets(line, sizeof(line), status) != nullptr) {
    if (strncmp(line, "TracerPid:", 10) == 0) {
      untraced = strcmp(line, "TracerPid:\t0\n") == 0;
      break;
    }
  }
  fclose(status);
  return untraced;
}
#endif

// Лише цифри: `strtol` узяв би ще й пробіли, знак і хвіст після числа.
bool ParseFd(const char* text, int* fd) {
  if (*text == '\0') {
    return false;
  }
  int value = 0;
  for (const char* c = text; *c != '\0'; ++c) {
    if (*c < '0' || *c > '9') {
      return false;
    }
    const int digit = *c - '0';
    if (value > (INT_MAX - digit) / 10) {
      return false;
    }
    value = value * 10 + digit;
  }
  *fd = value;
  return true;
}

}  // namespace

void HardenProcess() {
  // `prctl` першим: лише після нього новий трасувальник уже не приєднається, тож перевірка
  // нижче бачить усіх, хто встиг у вікні після `execve`.
  if (prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 ||
      prctl(PR_GET_DUMPABLE, 0, 0, 0, 0) != 0) {
    Refuse(kExitNotHardened);
  }
  // 1, а не 0: з нулем ядро ОС однаково віддає дамп програмі з `core_pattern` через `|`
  // (AUDIT.md P141). Жорсткої межі 0, поставленої ззовні, підняти не можна — лишається вона.
  struct rlimit now = {};
  if (getrlimit(RLIMIT_CORE, &now) != 0) {
    Refuse(kExitNotHardened);
  }
  const rlim_t most = now.rlim_max == 0 ? 0 : 1;
  const struct rlimit none = {most, most};
  if (setrlimit(RLIMIT_CORE, &none) != 0 ||
      getrlimit(RLIMIT_CORE, &now) != 0 || now.rlim_cur != most ||
      now.rlim_max != most) {
    Refuse(kExitNotHardened);
  }
#ifndef KG_DEV_BUILD
  if (!IsUntraced()) {
    Refuse(kExitTraced);
  }
#endif
}

int TakeIpcFd() {
  const char* text = getenv(kIpcFdEnv);
  if (text == nullptr) {
#ifdef KG_DEV_BUILD
    return kNoIpcFd;
#else
    Refuse(kExitBadIpcFd);
#endif
  }
  int fd = kNoIpcFd;
  // 0–2 — stdio: ядро їх не дає (`SpawnError::IpcFdIsStdio`).
  if (!ParseFd(text, &fd) || fd <= STDERR_FILENO) {
    Refuse(kExitBadIpcFd);
  }
  struct stat info = {};
  if (fstat(fd, &info) != 0 || !S_ISSOCK(info.st_mode)) {
    Refuse(kExitBadIpcFd);
  }
  const int flags = fcntl(fd, F_GETFD);
  if (flags == -1 || fcntl(fd, F_SETFD, flags | FD_CLOEXEC) == -1 ||
      unsetenv(kIpcFdEnv) != 0) {
    Refuse(kExitBadIpcFd);
  }
  return fd;
}
