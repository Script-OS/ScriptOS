	.attribute	4, 16
	.attribute	5, "rv64i2p1_m2p0_a2p1_f2p2_d2p2_c2p0_zicsr2p0_zifencei2p0_zmmul1p0_zaamo1p0_zalrsc1p0_zca1p0_zcd1p0"
	.file	"lowering.7601dbd142ac33b2-cgu.0"
	.section	.text.publication_lowering,"ax",@progbits
	.globl	publication_lowering
	.p2align	1
	.type	publication_lowering,@function
publication_lowering:
	sh	zero, 0(a0)
	fence	rw, w
	sh	a2, 0(a1)
	sw	zero, 0(a3)
	ret
.Lfunc_end0:
	.size	publication_lowering, .Lfunc_end0-publication_lowering

	.ident	"rustc version 1.98.1 (48a229cea 2026-09-01)"
	.section	".note.GNU-stack","",@progbits
