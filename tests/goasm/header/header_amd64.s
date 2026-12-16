#include "textflag.h"
#include "go_asm.h"

// func sumPoint(p *point) (int64, int)
TEXT ·sumPoint(SB), NOSPLIT, $0-24
	MOVQ p+0(FP), SI
	MOVLQSX point_x(SI), AX
	MOVLQSX point_y(SI), BX
	ADDQ BX, AX
	IMULQ $const_scale, AX
	ADDQ point_z(SI), AX
	MOVQ $const_big, BX
	ADDQ BX, AX
	MOVQ AX, ret+8(FP)
	MOVQ $point__size, ret1+16(FP)
	RET
