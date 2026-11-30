/* Solo para la CI: los compiladores de MSVC más nuevos rechazan `#if __has_include_next(...)`
 * en los encabezados de compatibilidad de espeak-ng (error C7780). En Windows esos encabezados
 * del sistema no existen, así que la respuesta correcta es 0. */
#ifndef __has_include_next
#define __has_include_next(x) 0
#endif
