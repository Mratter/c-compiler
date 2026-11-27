# Native benchmarks

The check builds each program from the same pinned source with each compiler. It runs one warm-up and seven timed executions per binary, rotating the order. The wall-clock measurement includes process startup and output capture. Each SQLite run creates a fresh database. The machine is shared, so reruns can give different timings.

The table reports median elapsed time and the executable’s ELF .text section. Every timed run must reproduce the GCC -O0 output. The zlib runner also decompresses the output and checks every input byte. Raw samples, output hashes, compiler versions and source pins are in [results/benchmarks.json](results/benchmarks.json).

## zlib

minigzip compresses a repeated binary and text payload.

| Compiler | Flags | Median (ms) | .text (bytes) | Time / GCC -O2 |
| --- | --- | ---: | ---: | ---: |
| gcc | -O0 | 40.94 | 84273 | 2.46 |
| gcc | -O2 | 16.65 | 57735 | 1.00 |
| clang-14 | -O0 | 40.58 | 91932 | 2.44 |
| clang-14 | -O2 | 13.65 | 67004 | 0.82 |
| project | -O0 | 82.13 | 246222 | 4.93 |
| project | -O2 | 80.79 | 248218 | 4.85 |

## lua

The interpreter fills and sorts integer tables, then computes a checksum.

| Compiler | Flags | Median (ms) | .text (bytes) | Time / GCC -O2 |
| --- | --- | ---: | ---: | ---: |
| gcc | -O0 | 190.42 | 249578 | 1.81 |
| gcc | -O2 | 105.06 | 179649 | 1.00 |
| clang-14 | -O0 | 175.67 | 266010 | 1.67 |
| clang-14 | -O2 | 94.76 | 194360 | 0.90 |
| project | -O0 | 770.17 | 625203 | 7.33 |
| project | -O2 | 741.33 | 565663 | 7.06 |

## sqlite

The database workload inserts rows, runs the six query groups, and reopens the database.

| Compiler | Flags | Median (ms) | .text (bytes) | Time / GCC -O2 |
| --- | --- | ---: | ---: | ---: |
| gcc | -O0 | 60.05 | 926141 | 1.14 |
| gcc | -O2 | 52.80 | 825113 | 1.00 |
| clang-14 | -O0 | 60.78 | 958695 | 1.15 |
| clang-14 | -O2 | 53.40 | 947744 | 1.01 |
| project | -O0 | 79.39 | 2268541 | 1.50 |
| project | -O2 | 81.16 | 2282985 | 1.54 |
