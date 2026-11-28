# CMake toolchain for building SDL3 for Android (arm64-v8a) from cargo (see .cargo/config.toml).
set(ANDROID_ABI arm64-v8a)
set(ANDROID_PLATFORM 26)
if(DEFINED ENV{NDK_HOME})
  include($ENV{NDK_HOME}/build/cmake/android.toolchain.cmake)
else()
  include($ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake)
endif()
