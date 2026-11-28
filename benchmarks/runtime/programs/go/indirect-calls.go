// indirect-calls — the equivalent-semantics Go peer for the tuonelang
// `indirect-calls` workload (ADR-0008 Tier 1, the table shape of ADR-0033
// Stage A). Each of 2,000,000 iterations steps a linear congruential generator
// and calls one of eight dissimilar handlers held in an array of **function
// values** (`[8]func(int64) int64`, the closest peer to tuonelang's fixed
// `[fn(take Int) -> Int; 8]` and to C's function-pointer array). The slot comes
// from the generator's state, so the compiler cannot know the target and cannot
// devirtualize the call. (The earlier workload passed one known `add`; issue
// #103.) The same handlers in the same order, the same seed, LCG and iteration
// count as the tuonelang program, all in `int64`; `main` exits with
// `acc % 256`, so the exit byte is 170.
package main

import "os"

func addPrime(x int64) int64   { return (x + 7919) % 1000003 }
func times31(x int64) int64    { return (x * 31) % 1000003 }
func xorMask(x int64) int64    { return (x ^ 370085) % 1000003 }
func square(x int64) int64     { return (x * x) % 1000003 }
func shiftLeft(x int64) int64  { return (x << 3) % 1000003 }
func shiftRight(x int64) int64 { return (x >> 2) + 12345 }
func mirror(x int64) int64     { return 1000002 - x }
func digits(x int64) int64     { return ((x%1000)*997 + x/1000) % 1000003 }

func dispatch(reps int64) int64 {
	table := [8]func(int64) int64{
		addPrime, times31, xorMask, square, shiftLeft, shiftRight, mirror, digits,
	}
	var state int64 = 42
	var acc int64 = 0
	for i := int64(0); i < reps; i++ {
		state = (state*1103515245 + 12345) % 2147483648
		handler := table[(state/65536)%8]
		acc = handler((acc + state) % 1000003)
	}
	return acc
}

func main() {
	// acc stays in 0..1000003; the exit byte is acc % 256.
	os.Exit(int(dispatch(2000000) % 256))
}
