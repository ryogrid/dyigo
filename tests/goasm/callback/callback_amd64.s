#include "textflag.h"
#include "funcdata.h"

// func callTwice(n int) int
TEXT ·callTwice(SB), $16-16
	NO_LOCAL_POINTERS
	MOVQ n+0(FP), AX
	MOVQ AX, 0(SP)
	CALL ·twice(SB)
	MOVQ 8(SP), AX
	ADDQ ·counter(SB), AX
	INCQ ·counter(SB)
	MOVQ AX, ret+8(FP)
	RET

// func callDescribe(n int) string
TEXT ·callDescribe(SB), $24-24
	NO_LOCAL_POINTERS
	MOVQ n+0(FP), AX
	MOVQ AX, 0(SP)
	CALL ·describe(SB)
	MOVQ 8(SP), AX
	MOVQ 16(SP), BX
	MOVQ AX, ret_base+8(FP)
	MOVQ BX, ret_len+16(FP)
	RET
