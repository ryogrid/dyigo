#include "textflag.h"

DATA tbl<>+0(SB)/8, $0x0102030405060708
DATA tbl<>+8(SB)/8, $0x1112131415161718
GLOBL tbl<>(SB), RODATA|NOPTR, $16

TEXT ·nothing(SB), NOSPLIT, $0-0
	RET

TEXT ·add(SB), NOSPLIT, $0-24
	MOVQ a+0(FP), AX
	ADDQ b+8(FP), AX
	MOVQ AX, ret+16(FP)
	RET

// func add3(a int8, b int64, c int32) (int64, bool)
TEXT ·add3(SB), NOSPLIT, $0-33
	MOVBQSX a+0(FP), AX
	ADDQ b+8(FP), AX
	MOVLQSX c+16(FP), BX
	ADDQ BX, AX
	MOVQ AX, ret+24(FP)
	SETGT ret1+32(FP)
	RET

// func pair(s string, x float64) (int, float64)
TEXT ·pair(SB), NOSPLIT, $0-40
	MOVQ s_len+8(FP), AX
	MOVQ AX, ret+24(FP)
	MOVSD x+16(FP), X0
	ADDSD X0, X0
	MOVSD X0, ret1+32(FP)
	RET

// func sum(xs []int) int
TEXT ·sum(SB), NOSPLIT, $0-32
	MOVQ xs_base+0(FP), SI
	MOVQ xs_len+8(FP), CX
	XORQ AX, AX
loop:
	TESTQ CX, CX
	JE done
	ADDQ (SI), AX
	ADDQ $8, SI
	DECQ CX
	JMP loop
done:
	MOVQ AX, ret+24(FP)
	RET

TEXT ·table(SB), NOSPLIT, $0-16
	MOVOU tbl<>(SB), X0
	MOVOU X0, ret+0(FP)
	RET
