package chacha8rand

import _ "unsafe" // for linkname

// Implemented by crates/rt/src/chacha8.rs, where the oracle has assembly.

//go:linkname rt_chacha8_block rt_chacha8_block
//go:noescape
func rt_chacha8_block(seed *[4]uint64, blocks *[32]uint64, counter uint32)

func block(seed *[4]uint64, blocks *[32]uint64, counter uint32) {
	rt_chacha8_block(seed, blocks, counter)
}
