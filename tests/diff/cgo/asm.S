	.text
	.globl from_asm
	.type from_asm,@function
from_asm:
	lea 1(%rdi,%rdi,2), %eax
	ret
	.section .note.GNU-stack,"",@progbits
