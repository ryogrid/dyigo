#include "textflag.h"

// func load(p *int) int
TEXT ·load(SB), NOSPLIT, $0-16
	MOVQ p+0(FP), AX
	MOVQ (AX), AX
	INCQ AX
	MOVQ AX, ret+8(FP)
	RET
