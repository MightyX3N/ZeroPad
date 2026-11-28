# CMake toolchain for building SDL3 for Android (armeabi-v7a) from cargo (see .cargo/config.toml).
set(ANDROID_ABI armeabi-v7a)
set(ANDROID_PLATFORM 26)
if(DEFINED ENV{NDK_HOME})
  include($ENV{NDK_HOME}/build/cmake/android.toolchain.cmake)
else()
  include($ENV{ANDROID_NDK_HOME}/build/cmake/android.toolchain.cmake)
endif()
