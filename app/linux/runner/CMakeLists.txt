cmake_minimum_required(VERSION 3.13)
project(runner LANGUAGES CXX)

# Define the application target. To change its name, change BINARY_NAME in the
# top-level CMakeLists.txt, not the value here, or `flutter run` will no longer
# work.
#
# Any new source files that you add to the application should be added here.
add_executable(${BINARY_NAME}
  "bridge_texture.cc"
  "clipboard.cc"
  "full_screen.cc"
  "main.cc"
  "my_application.cc"
  "process_guard.cc"
  "${FLUTTER_MANAGED_DIR}/generated_plugin_registrant.cc"
)

# Apply the standard set of build settings. This can be removed for applications
# that need different build settings.
apply_standard_settings(${BINARY_NAME})

# Add preprocessor definitions for the application ID.
add_definitions(-DAPPLICATION_ID="${APPLICATION_ID}")

# Послаблення для розробника — лише в названих конфігураціях: невідома чи нова
# збирається суворо, як release (process_guard.h).
target_compile_definitions(${BINARY_NAME} PRIVATE
  "$<$<OR:$<CONFIG:Debug>,$<CONFIG:Profile>>:KG_DEV_BUILD>")

# Add dependency libraries. Add any application-specific dependencies here.
target_link_libraries(${BINARY_NAME} PRIVATE flutter)
target_link_libraries(${BINARY_NAME} PRIVATE PkgConfig::GTK)
# bridge_texture.cc знаходить функції мосту в уже завантаженій бібліотеці.
target_link_libraries(${BINARY_NAME} PRIVATE ${CMAKE_DL_LIBS})

target_include_directories(${BINARY_NAME} PRIVATE "${CMAKE_SOURCE_DIR}")
