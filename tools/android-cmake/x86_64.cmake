# CMake toolchain for building SDL3 for Android (x86_64) from cargo (see .cargo/config.toml).
set(ANDROID_ABI x86_64)
set(ANDROID_PLATFORM 26)
if(DEFINED ENV{NDK_HOME})
  include($ENV{NDK_HOME}/build/cmake/android.toolchain.cmake)
else()
  include($ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake)
endif()
