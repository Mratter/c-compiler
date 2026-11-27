# Native benchmarks

The check builds each program from the same pinned source with each compiler. It runs one warm-up and seven timed executions per binary, rotating the order. The wall-clock measurement includes process startup and output capture. Each SQLite run creates a fresh database. The machine is shared, so reruns can give different timings.

The table reports median elapsed time and the executable’s ELF .text section. Every timed run must reproduce the GCC -O0 output. The zlib runner also decompresses the output and checks every input byte. Raw samples, output hashes, compiler versions and source pins are in [results/benchmarks.json](results/benchmarks.json).

## zlib

minigzip compresses a repeated binary and text payload.

| Compiler | Flags | Median (ms) | .text (bytes) | Time / GCC -O2 |
| --- | --- | ---: | ---: | ---: |
| gcc | -O0 | 40.84 | 84273 | 2.47 |
| gcc | -O2 | 16.56 | 57735 | 1.00 |
| clang-14 | -O0 | 39.92 | 91932 | 2.41 |
| clang-14 | -O2 | 13.42 | 67004 | 0.81 |
| project | -O0 | 83.51 | 260707 | 5.04 |
| project | -O2 | 82.11 | 263715 | 4.96 |

## lua

The interpreter fills and sorts integer tables, then computes a checksum.

| Compiler | Flags | Median (ms) | .text (bytes) | Time / GCC -O2 |
| --- | --- | ---: | ---: | ---: |
| gcc | -O0 | 189.05 | 249578 | 1.78 |
| gcc | -O2 | 106.36 | 179649 | 1.00 |
| clang-14 | -O0 | 176.38 | 266010 | 1.66 |
| clang-14 | -O2 | 95.47 | 194360 | 0.90 |
| project | -O0 | 772.96 | 630522 | 7.27 |
| project | -O2 | 731.50 | 571176 | 6.88 |

## sqlite

The database workload inserts rows, runs the six query groups, and reopens the database.

| Compiler | Flags | Median (ms) | .text (bytes) | Time / GCC -O2 |
| --- | --- | ---: | ---: | ---: |
| gcc | -O0 | 59.83 | 926141 | 1.13 |
| gcc | -O2 | 53.16 | 825113 | 1.00 |
| clang-14 | -O0 | 58.81 | 958695 | 1.11 |
| clang-14 | -O2 | 52.98 | 947744 | 1.00 |
| project | -O0 | 78.95 | 2303525 | 1.49 |
| project | -O2 | 79.26 | 2320334 | 1.49 |
