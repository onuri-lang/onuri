| Language | S (ms) | C (ms) | L of this prototype | 5 x L | naive s/turn | half s/turn | naive predicted CPU per heavy case | half predicted | worst-case 5 x L | margin (naive / 2,500 s) |
|---|---|---|---|---|---|---|---|---|---|---|
| python | 17.9 | 25.6 | 50 s (3.44 x 7.69 = 26.4) | 250 s | 5.15e-07 | 9.23e-07 | 1.34e+07 s | 1.41e+07 s | 2,500 s | 5.37e+03x |
| rust | 2.3 | 2.5 | 1 s (3.44 x 0.231 = 0.796) | 5 s | 6.02e-09 | 1.08e-08 | 1.57e+05 s | 1.65e+05 s | 2,500 s | 62.8x |
| ts | 106.1 | 182.2 | 500 s (3.44 x 76.2 = 262) | 2500 s | 4.11e-08 | 8.37e-08 | 1.07e+06 s | 1.28e+06 s | 2,500 s | 429x |

Capped heavy runs (RLIMIT_CPU):
- rust half heavy32-1: 59.9 s CPU, killed:SIGXCPU (limit 60 s)
- python half heavy32-1: 59.9 s CPU, killed:SIGXCPU (limit 60 s)
- ts half heavy32-1: 59.9 s CPU, killed:SIGXCPU (limit 60 s)
- rust naive heavy32-1: 59.9 s CPU, killed:SIGXCPU (limit 60 s)
- python naive heavy32-1: 59.9 s CPU, killed:SIGXCPU (limit 60 s)
- ts naive heavy32-1: 60.0 s CPU, killed:SIGXCPU (limit 60 s)
- rust half heavy32-2: 59.9 s CPU, killed:SIGXCPU (limit 60 s)
- python half heavy32-2: 59.9 s CPU, killed:SIGXCPU (limit 60 s)
- ts half heavy32-2: 60.8 s CPU, killed:SIGXCPU (limit 60 s)
- rust naive heavy32-2: 60.0 s CPU, killed:SIGXCPU (limit 60 s)
- python naive heavy32-2: 60.0 s CPU, killed:SIGXCPU (limit 60 s)
- ts naive heavy32-2: 60.0 s CPU, killed:SIGXCPU (limit 60 s)

Onuri, heavy32-1: naive >= 2.61e+13 steps (one per loop turn at least): 3.26e+03 x the 8e9 bar on this case alone
Onuri, heavy32-2: naive >= 2.74e+13 steps (one per loop turn at least): 3.42e+03 x the 8e9 bar on this case alone
Onuri, heavy32-3: naive >= 2.68e+13 steps (one per loop turn at least): 3.35e+03 x the 8e9 bar on this case alone
