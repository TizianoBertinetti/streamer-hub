# Verifica en la tabla de importaciones que el exe no pida el runtime de Visual C++. Uso:
# python tools/verificar_crt.py <exe>
# No alcanza con buscar el nombre de la DLL en el archivo: el mod .asi que va adentro lo nombra.
import struct
import sys


def imports(data):
    """Las DLL de la tabla de importaciones (normal y diferida) de un PE de 64 bits."""
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    sections = struct.unpack_from("<H", data, pe + 6)[0]
    optional = pe + 24
    first = optional + struct.unpack_from("<H", data, pe + 20)[0]
    table = [struct.unpack_from("<IIII", data, first + 40 * i + 8) for i in range(sections)]

    def offset(rva):
        return next(raw + rva - va for size, va, raw_size, raw in table if va <= rva < va + max(size, raw_size))

    names = []
    # (número de directorio, tamaño de cada entrada, campo con el nombre)
    for directory, step, field in ((1, 20, 3), (13, 32, 1)):
        rva = struct.unpack_from("<I", data, optional + 112 + 8 * directory)[0]
        if not rva:
            continue
        at = offset(rva)
        while True:
            name = struct.unpack_from("<I", data, at + 4 * field)[0]
            if not name:
                break
            start = offset(name)
            names.append(data[start:data.index(b"\0", start)].decode("ascii"))
            at += step
    return names


def runtime(names):
    return [n for n in names if n.lower().startswith(("vcruntime", "msvcp", "concrt", "api-ms-win-crt"))]


def main(path):
    with open(path, "rb") as file:
        names = imports(file.read())
    if not names:
        sys.exit(f"{path}: no pude leer las importaciones")
    found = runtime(names)
    if found:
        sys.exit(f"{path} pide {', '.join(found)}: el CRT no quedó estático")
    print(f"{path}: no pide el runtime de Visual C++")


if __name__ == "__main__":
    main(sys.argv[1])
