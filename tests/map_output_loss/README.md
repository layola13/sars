# DEF-sars-map-output-loss regression harness

Self-built substitutes for the unreachable `sla+sars` W2 (1 MB word-frequency)
comparison. Each program inserts many distinct keys into the SA std `HashMap`
(both pointer-key and string-key paths), then checks `MAP_LEN`, `MAP_CONTAINS_KEY`
/ `MAP_GET_STR` and `MAP_ITER` for silent entry loss.

Run from the repo root (paths are relative to this directory):

```
./target/debug/sars run tests/map_output_loss/map_repro.sa
./target/debug/sars build-exe tests/map_output_loss/map_iter_print.sa -o /tmp/map_iter && /tmp/map_iter
```

Both the interpreter and the C backend currently report all entries present;
these fixtures guard against future silent drops and are ready to be replaced
by the exact `sla`-emitted W2 program once that material is available.
