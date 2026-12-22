# Lo que compila CMake (espeak-ng) usa el mismo runtime de C++ estático que el exe (ver .cargo/config.toml).
# espeak-ng declara un CMake viejo, así que CMAKE_MSVC_RUNTIME_LIBRARY no le llega: se fijan las opciones de
# compilación, que si no traen /MD y el enlace falla.
set(CMAKE_C_FLAGS_RELEASE "/MT /O2 /Ob2 /DNDEBUG" CACHE STRING "" FORCE)
set(CMAKE_CXX_FLAGS_RELEASE "/MT /O2 /Ob2 /DNDEBUG" CACHE STRING "" FORCE)
