# Рушій дзвінків: tgcalls і tg_owt в одній бібліотеці libkilogram_calls.so (LGPL) і малий хост
# kilogram-call. Що звідки взято й чому — UPSTREAM.md, версії — versions.toml.
#
#   cmake -S third_party/calls -B target/calls -G Ninja && cmake --build target/calls -j4
#   ctest --test-dir target/calls --output-on-failure
cmake_minimum_required(VERSION 3.25)
if (NOT CMAKE_BUILD_TYPE)
    set(CMAKE_BUILD_TYPE Release CACHE STRING "" FORCE)
endif()
project(kilogram_calls LANGUAGES C CXX)

if (NOT CMAKE_SYSTEM_NAME STREQUAL "Linux")
    message(FATAL_ERROR "Поки лише Linux: Android і Windows — фази 10 і 11.")
endif()

# Лише для розбору несправностей: stderr рушія не йде в /dev/null. У пакет така збірка не йде.
option(KG_CALL_DEV "Лишити stderr рушія" OFF)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CMAKE_CXX_VISIBILITY_PRESET hidden)
set(CMAKE_C_VISIBILITY_PRESET hidden)
set(CMAKE_VISIBILITY_INLINES_HIDDEN ON)
set(CMAKE_C_FLAGS_RELEASE "-O2 -DNDEBUG")
set(CMAKE_CXX_FLAGS_RELEASE "-O2 -DNDEBUG")

# Однаково для tg_owt, tgcalls і нашого коду: журнал вимкнено збіркою (інваріант 8), а код, що
# розбирає байти з мережі, — з захистами компілятора.
add_compile_definitions(RTC_DISABLE_LOGGING _GLIBCXX_ASSERTIONS)
add_compile_options(-ffunction-sections -fdata-sections -fstack-protector-strong
    -U_FORTIFY_SOURCE -D_FORTIFY_SOURCE=3)
add_link_options(-Wl,-z,relro,-z,now,-z,noexecstack,--gc-sections,--as-needed)

# Поріг abseil — наш: замість старого tg_owt мовчки шукав би свій submodule, якого ми не завантажуємо.
find_package(absl REQUIRED)
if (absl_VERSION VERSION_LESS 20260107)
    message(FATAL_ERROR "abseil ${absl_VERSION}: потрібен 20260107 чи новіший")
endif()
find_package(OpenSSL 3.0 REQUIRED)
find_package(ZLIB REQUIRED)
find_package(Threads REQUIRED)

include(cmake/stage.cmake)
kg_stage(tg_owt ${CMAKE_CURRENT_SOURCE_DIR}/tg_owt COPY CMakeLists.txt cmake LINKS src)
kg_stage(tgcalls ${CMAKE_CURRENT_SOURCE_DIR}/tgcalls COPY tgcalls)

set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(TG_OWT_USE_X11 OFF CACHE BOOL "" FORCE)
set(TG_OWT_USE_PIPEWIRE OFF CACHE BOOL "" FORCE)
set(TG_OWT_BUILD_AUDIO_BACKENDS OFF CACHE BOOL "" FORCE)
add_subdirectory(${CMAKE_CURRENT_BINARY_DIR}/stage/tg_owt ${CMAKE_CURRENT_BINARY_DIR}/tg_owt
    EXCLUDE_FROM_ALL)

# Лише те, що потрібне двом рушіям 1:1. Не збираємо InstanceV2CompatImpl (версія 14.0.0) з його
# перекладачем сигналізації, FakeVideoTrackSource і порожній ThreadLocalObject.cpp.
set(tgcalls_src ${CMAKE_CURRENT_BINARY_DIR}/stage/tgcalls/tgcalls)
add_library(tgcalls OBJECT
    ${tgcalls_src}/AudioDeviceHelper.cpp
    ${tgcalls_src}/ChannelManager.cpp
    ${tgcalls_src}/CodecSelectHelper.cpp
    ${tgcalls_src}/CryptoHelper.cpp
    ${tgcalls_src}/EncryptedConnection.cpp
    ${tgcalls_src}/FakeAudioDeviceModule.cpp
    ${tgcalls_src}/FieldTrialsConfig.cpp
    ${tgcalls_src}/Instance.cpp
    ${tgcalls_src}/LogSinkImpl.cpp
    ${tgcalls_src}/Message.cpp
    ${tgcalls_src}/SctpDataChannelProviderInterfaceImpl.cpp
    ${tgcalls_src}/StaticThreads.cpp
    ${tgcalls_src}/TurnCustomizerImpl.cpp
    ${tgcalls_src}/VideoCaptureInterface.cpp
    ${tgcalls_src}/VideoCaptureInterfaceImpl.cpp
    ${tgcalls_src}/third-party/json11.cpp
    ${tgcalls_src}/utils/gzip.cpp
    ${tgcalls_src}/v2/ContentNegotiation.cpp
    ${tgcalls_src}/v2/CustomDcSctpSocket.cpp
    ${tgcalls_src}/v2/ExternalSignalingConnection.cpp
    ${tgcalls_src}/v2/InstanceNetworking.cpp
    ${tgcalls_src}/v2/InstanceV2Impl.cpp
    ${tgcalls_src}/v2/InstanceV2ReferenceImpl.cpp
    ${tgcalls_src}/v2/MtProtoDtlsTransport.cpp
    ${tgcalls_src}/v2/NativeNetworkingImpl.cpp
    ${tgcalls_src}/v2/RawTcpSocket.cpp
    ${tgcalls_src}/v2/ReflectorPort.cpp
    ${tgcalls_src}/v2/ReflectorRelayPortFactory.cpp
    ${tgcalls_src}/v2/Signaling.cpp
    ${tgcalls_src}/v2/SignalingConnection.cpp
    ${tgcalls_src}/v2/SignalingEncryption.cpp
    ${tgcalls_src}/v2/SignalingSctpConnection.cpp
    ${tgcalls_src}/v2/VideoStatsLog.cpp)
# shim — перед джерелами: group/ у них немає, його заголовки — наші.
target_include_directories(tgcalls PUBLIC engine/shim ${tgcalls_src} ${CMAKE_CURRENT_BINARY_DIR}/stage/tgcalls)
target_compile_definitions(tgcalls PUBLIC WEBRTC_DISABLE_H265)
target_compile_options(tgcalls PRIVATE -w)
target_link_libraries(tgcalls PUBLIC tg_owt OpenSSL::SSL OpenSSL::Crypto ZLIB::ZLIB)

# Назовні — лише kg_call_*: решта символів прихована, щоб хост не залежав від ABI WebRTC.
add_library(kilogram_calls SHARED engine/kg_call.cpp engine/platform.cpp engine/sframe_stub.cpp)
target_include_directories(kilogram_calls PUBLIC engine)
target_link_libraries(kilogram_calls PRIVATE tgcalls Threads::Threads)
# Заголовки WebRTC сповнені застарілого; решта попереджень — про наш код.
target_compile_options(kilogram_calls PRIVATE -Wall -Wno-deprecated-declarations -Wno-attributes -Wno-unknown-pragmas)
target_link_options(kilogram_calls PRIVATE -Wl,--no-undefined
    -Wl,--version-script=${CMAKE_CURRENT_SOURCE_DIR}/engine/exports.map)
set_target_properties(kilogram_calls PROPERTIES LINK_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/engine/exports.map)

add_executable(kilogram-call host/main.cpp)
target_compile_options(kilogram-call PRIVATE -Wall -Wextra -Wpedantic -Werror -Wno-missing-field-initializers)
target_link_libraries(kilogram-call PRIVATE kilogram_calls)
set_target_properties(kilogram-call PROPERTIES BUILD_RPATH_USE_ORIGIN ON INSTALL_RPATH "$ORIGIN")
if (KG_CALL_DEV)
    target_compile_definitions(kilogram-call PRIVATE KG_CALL_DEV)
endif()
include(CheckPIESupported)
check_pie_supported()

enable_testing()
add_executable(duel test/duel.cpp)
target_compile_options(duel PRIVATE -Wall -Wextra -Wpedantic -Werror -Wno-missing-field-initializers)
target_include_directories(duel PRIVATE engine)
# Той самий фільтр seccomp, що й у ядра: файл звіряє тест kg-platform-linux (src/seccomp.rs).
set(filter ${CMAKE_CURRENT_SOURCE_DIR}/test/filter.txt)
foreach (version 7.0.0 8.0.0 9.0.0 10.0.0 11.0.0 12.0.0 13.0.0)
    add_test(NAME call-${version} COMMAND ${CMAKE_CURRENT_SOURCE_DIR}/test/netns.sh
        $<TARGET_FILE:duel> $<TARGET_FILE:kilogram-call> ${filter} ${version})
endforeach()
add_test(NAME binary COMMAND ${CMAKE_CURRENT_SOURCE_DIR}/test/binary.py
    $<TARGET_FILE:kilogram_calls> $<TARGET_FILE:kilogram-call>)

# Обидва рушії під strace: файлів не створюють; видно, що з дозволеного фільтром вони справді кличуть.
find_program(KG_STRACE strace)
if (KG_STRACE)
    foreach (version 11.0.0 13.0.0)
        set(trace ${CMAKE_CURRENT_BINARY_DIR}/trace/${version})
        file(MAKE_DIRECTORY ${trace})
        add_test(NAME trace-${version} COMMAND ${CMAKE_CURRENT_SOURCE_DIR}/test/netns.sh
            $<TARGET_FILE:duel> $<TARGET_FILE:kilogram-call> ${filter} ${version} ${trace})
        set_tests_properties(trace-${version} PROPERTIES FIXTURES_SETUP trace)
        list(APPEND traces ${trace}/alice.strace ${trace}/bob.strace)
    endforeach()
    add_test(NAME syscalls COMMAND ${CMAKE_CURRENT_SOURCE_DIR}/test/syscalls.py ${traces})
    set_tests_properties(syscalls PROPERTIES FIXTURES_REQUIRED trace)
endif()
