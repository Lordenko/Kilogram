// Фазинг json11: ним рушій розбирає сигнали співрозмовника. Рядок, що розібрався, мусить розібратись
// і після запису. Команда — UPSTREAM.md, «Перевірки».
#include <cstdint>
#include <cstdlib>
#include <string>

#include "third-party/json11.hpp"

extern "C" int LLVMFuzzerTestOneInput(const uint8_t *data, size_t size) {
    std::string error;
    const auto parsed = json11::Json::parse(std::string(reinterpret_cast<const char *>(data), size), error);
    if (!error.empty()) return 0;
    const auto again = json11::Json::parse(parsed.dump(), error);
    if (!error.empty()) std::abort();
    // Те, що читає tgcalls: поля об'єкта й елементи масиву, яких може й не бути.
    (void)parsed["@type"].string_value();
    for (const auto &item : parsed.array_items()) (void)item["id"].int_value();
    return 0;
}
