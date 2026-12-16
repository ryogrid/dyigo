#include "textflag.h"

// func copyBytes(dst, src *byte, n int)
TEXT ·copyBytes(SB), $24-24
	MOVQ dst+0(FP), AX
	MOVQ AX, 0(SP)
	MOVQ src+8(FP), AX
	MOVQ AX, 8(SP)
	MOVQ n+16(FP), AX
	MOVQ AX, 16(SP)
	CALL runtime·memmove(SB)
	RET

// func bigFrame(x int) int
TEXT ·bigFrame(SB), $4096-16
	MOVQ x+0(FP), AX
	MOVQ AX, 4000(SP)
	MOVQ AX, 0(SP)
	MOVQ 4000(SP), BX
	ADDQ 0(SP), BX
	MOVQ BX, ret+8(FP)
	RET
