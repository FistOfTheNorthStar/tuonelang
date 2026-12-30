# Wycheproof vectors

Test vectors from [C2SP/wycheproof](https://github.com/C2SP/wycheproof),
`testvectors_v1/`, copied **unmodified** at commit
`cb2308fa39a7451e03405ef4796d62dc9924d82d`. They are licensed under the Apache
License 2.0; see [`LICENSE`](LICENSE) in this directory.

`crates/tuo-cli/tests/wycheproof.rs` compiles one tuonelang program on both
native backends, feeds it every vector, and compares its answers with the
published ones. RFC vectors show that a correct input gives the correct
output; these are chosen to break implementations, so most of what they add is
malformed input that must be refused.

Each file is pinned by its SHA-256 and its test count in that test, so a
changed file or a vector that is not run is a failure. To update, copy the new
files and change the commit above and the pins together.

Passing says these inputs are handled correctly. It is not an audit, and it
says nothing about timing.
