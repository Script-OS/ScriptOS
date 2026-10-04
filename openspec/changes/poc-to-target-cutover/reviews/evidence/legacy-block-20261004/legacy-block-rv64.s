	.attribute	4, 16
	.attribute	5, "rv64i2p1_m2p0_a2p1_f2p2_d2p2_c2p0_zicsr2p0_zifencei2p0_zmmul1p0_zaamo1p0_zalrsc1p0_zca1p0_zcd1p0"
	.file	"virtio_blk.82bbc2bec696d63-cgu.0"
	.section	.text._RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4init,"ax",@progbits
	.globl	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4init
	.p2align	1
	.type	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4init,@function
_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4init:
	li	a1, 0
	tail	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8init_nth
.Lfunc_end0:
	.size	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4init, .Lfunc_end0-_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4init

	.section	.text._RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4reap,"ax",@progbits
	.globl	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4reap
	.p2align	1
	.type	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4reap,@function
_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4reap:
	fence	r, rw
	ld	a1, 8(a0)
	lhu	a2, 48(a0)
	lhu	a4, 294(a1)
	bne	a4, a2, .LBB1_4
	lui	a3, 1048332
	addi	a3, a3, -577
.LBB1_2:
	addiw	a3, a3, 1
	beqz	a3, .LBB1_5
	lhu	a4, 294(a1)
	beq	a4, a2, .LBB1_2
.LBB1_4:
	sh	a4, 48(a0)
	lbu	a1, 528(a1)
	li	a0, 0
	ret
.LBB1_5:
	li	a0, 1
	li	a1, 1
	ret
.Lfunc_end1:
	.size	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4reap, .Lfunc_end1-_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk4reap

	.section	.text._RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7enqueue,"ax",@progbits
	.globl	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7enqueue
	.p2align	1
	.type	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7enqueue,@function
_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7enqueue:
	ld	a4, 8(a0)
	sw	a3, 512(a4)
	sw	zero, 516(a4)
	sw	a1, 520(a4)
	srli	a1, a1, 32
	sw	a1, 524(a4)
	li	a1, -1
	sb	a1, 528(a4)
	ld	a1, 16(a0)
	addi	a0, a1, 512
	sw	a0, 0(a4)
	srli	a0, a0, 32
	sw	a0, 4(a4)
	li	a0, 16
	sw	a0, 8(a4)
	li	a0, 1
	sh	a0, 12(a4)
	sh	a0, 14(a4)
	sw	a2, 16(a4)
	srli	a2, a2, 32
	sw	a2, 20(a4)
	li	a2, 512
	addi	a1, a1, 528
	sw	a2, 24(a4)
	li	a2, 1
	bnez	a3, .LBB2_2
	li	a2, 3
.LBB2_2:
	sh	a2, 28(a4)
	li	a2, 2
	sh	a2, 30(a4)
	sw	a1, 32(a4)
	srli	a1, a1, 32
	sw	a1, 36(a4)
	sw	a0, 40(a4)
	sh	a2, 44(a4)
	sh	zero, 46(a4)
	lh	a0, 258(a4)
	slli	a1, a0, 1
	addi	a0, a0, 1
	andi	a1, a1, 30
	add	a1, a1, a4
	sh	zero, 260(a1)
	sh	a0, 258(a4)
	fence	rw, w
	ret
.Lfunc_end2:
	.size	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7enqueue, .Lfunc_end2-_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7enqueue

	.section	.text._RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7try_one,"ax",@progbits
	.p2align	1
	.type	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7try_one,@function
_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7try_one:
	ld	a3, 8(a0)
	ld	a4, 16(a0)
	srli	a5, a1, 32
	sw	a2, 512(a3)
	sw	zero, 516(a3)
	sw	a1, 520(a3)
	li	a1, -1
	sw	a5, 524(a3)
	li	a5, 16
	sb	a1, 528(a3)
	addi	a1, a4, 512
	sw	a1, 0(a3)
	srli	a1, a1, 32
	sw	a1, 4(a3)
	li	a1, 1
	sw	a5, 8(a3)
	addi	a5, a4, 1024
	sh	a1, 12(a3)
	sh	a1, 14(a3)
	sw	a5, 16(a3)
	srli	a5, a5, 32
	sw	a5, 20(a3)
	li	a5, 512
	addi	a4, a4, 528
	sw	a5, 24(a3)
	li	a5, 1
	bnez	a2, .LBB3_2
	li	a5, 3
.LBB3_2:
	sh	a5, 28(a3)
	li	a2, 2
	sh	a2, 30(a3)
	sw	a4, 32(a3)
	srli	a4, a4, 32
	sw	a4, 36(a3)
	sw	a1, 40(a3)
	sh	a2, 44(a3)
	sh	zero, 46(a3)
	lh	a1, 258(a3)
	slli	a2, a1, 1
	addi	a1, a1, 1
	andi	a2, a2, 30
	add	a2, a2, a3
	sh	zero, 260(a2)
	sh	a1, 258(a3)
	fence	rw, w
	ld	a1, 0(a0)
	sw	zero, 80(a1)
	fence	r, rw
	ld	a1, 8(a0)
	lhu	a2, 48(a0)
	lhu	a4, 294(a1)
	bne	a4, a2, .LBB3_6
	lui	a3, 1048332
	addi	a3, a3, -577
.LBB3_4:
	addiw	a3, a3, 1
	beqz	a3, .LBB3_7
	lhu	a4, 294(a1)
	beq	a4, a2, .LBB3_4
.LBB3_6:
	sh	a4, 48(a0)
	lbu	a0, 528(a1)
	zext.b	a0, a0
	seqz	a0, a0
	addi	a0, a0, 1
	ret
.LBB3_7:
	li	a0, 1
	ret
.Lfunc_end3:
	.size	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7try_one, .Lfunc_end3-_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7try_one

	.section	.text._RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8init_nth,"ax",@progbits
	.globl	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8init_nth
	.p2align	1
	.type	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8init_nth,@function
_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8init_nth:
	ld	a3, 0(a0)
	li	a2, 1
	sw	a2, 44(a0)
	bnez	a3, .LBB4_2
	lui	a3, 65537
.LBB4_2:
	lw	a4, 0(a3)
	lw	a5, 8(a3)
	lui	a2, 476967
	addi	a2, a2, -1674
	li	a7, 0
	bne	a4, a2, .LBB4_6
	li	a4, 2
	bne	a5, a4, .LBB4_6
	beqz	a1, .LBB4_34
	li	a7, 1
.LBB4_6:
	lui	a5, 1
	add	a5, a5, a3
	lw	a4, 0(a5)
	lw	a6, 8(a5)
	bne	a4, a2, .LBB4_10
	li	a2, 2
	bne	a6, a2, .LBB4_10
	beq	a7, a1, .LBB4_33
	addi	a7, a7, 1
.LBB4_10:
	lui	a5, 2
	add	a5, a5, a3
	lw	a2, 0(a5)
	lw	a4, 8(a5)
	lui	a6, 476967
	addi	a6, a6, -1674
	bne	a2, a6, .LBB4_14
	li	a2, 2
	bne	a4, a2, .LBB4_14
	beq	a7, a1, .LBB4_33
	addi	a7, a7, 1
.LBB4_14:
	lui	a5, 3
	add	a5, a5, a3
	lw	a2, 0(a5)
	lw	a4, 8(a5)
	bne	a2, a6, .LBB4_18
	li	a2, 2
	bne	a4, a2, .LBB4_18
	beq	a7, a1, .LBB4_33
	addi	a7, a7, 1
.LBB4_18:
	lui	a5, 4
	add	a5, a5, a3
	lw	a2, 0(a5)
	lw	a4, 8(a5)
	lui	a6, 476967
	addi	a6, a6, -1674
	bne	a2, a6, .LBB4_22
	li	a2, 2
	bne	a4, a2, .LBB4_22
	beq	a7, a1, .LBB4_33
	addi	a7, a7, 1
.LBB4_22:
	lui	a5, 5
	add	a5, a5, a3
	lw	a2, 0(a5)
	lw	a4, 8(a5)
	bne	a2, a6, .LBB4_26
	li	a2, 2
	bne	a4, a2, .LBB4_26
	beq	a7, a1, .LBB4_33
	addi	a7, a7, 1
.LBB4_26:
	lui	a5, 6
	add	a5, a5, a3
	lw	a4, 0(a5)
	lw	a2, 8(a5)
	lui	a6, 476967
	addi	a6, a6, -1674
	bne	a4, a6, .LBB4_30
	li	a4, 2
	bne	a2, a4, .LBB4_30
	beq	a7, a1, .LBB4_33
	addi	a7, a7, 1
.LBB4_30:
	lui	a5, 7
	add	a5, a5, a3
	lw	a4, 0(a5)
	lw	a3, 8(a5)
	li	a2, 0
	bne	a4, a6, .LBB4_39
	li	a4, 2
	bne	a3, a4, .LBB4_39
	bne	a7, a1, .LBB4_39
.LBB4_33:
	mv	a3, a5
	beqz	a5, .LBB4_40
.LBB4_34:
	li	a2, 0
	sd	a3, 0(a0)
	lw	a5, 4(a3)
	sw	a5, 24(a0)
	lw	a1, 8(a3)
	li	a4, 2
	li	a6, 1
	sw	a1, 28(a0)
	sw	a4, 44(a0)
	bne	a5, a6, .LBB4_39
	bne	a1, a4, .LBB4_39
	sw	zero, 112(a3)
	li	a1, 1
	li	a2, 3
	lui	a4, 1
	sw	a1, 112(a3)
	sw	a2, 112(a3)
	sw	zero, 20(a3)
	lw	zero, 16(a3)
	sw	zero, 36(a3)
	sw	zero, 32(a3)
	sw	a4, 40(a3)
	sw	a2, 44(a0)
	sw	zero, 48(a3)
	lw	a2, 52(a3)
	li	a1, 16
	bltu	a2, a1, .LBB4_40
	sw	a1, 56(a3)
	li	a1, 4
	sw	a1, 60(a3)
	ld	a2, 16(a0)
	srli	a2, a2, 12
	sw	a2, 64(a3)
	ld	a2, 8(a0)
	sh	zero, 256(a2)
	sh	zero, 258(a2)
	sh	zero, 292(a2)
	sh	zero, 294(a2)
	li	a2, 7
	sh	zero, 48(a0)
	sw	a2, 112(a3)
	lw	a2, 112(a3)
	slli	a2, a2, 61
	srli	a2, a2, 63
	sb	a2, 40(a0)
	sw	a1, 44(a0)
	beqz	a2, .LBB4_39
	lwu	a1, 256(a3)
	lw	a2, 260(a3)
	sw	zero, 44(a0)
	slli	a2, a2, 32
	or	a1, a1, a2
	sd	a1, 32(a0)
	li	a2, 2
.LBB4_39:
	mv	a0, a2
	ret
.LBB4_40:
	li	a0, 0
	ret
.Lfunc_end4:
	.size	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8init_nth, .Lfunc_end4-_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8init_nth

	.section	.text._RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8transfer,"ax",@progbits
	.globl	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8transfer
	.p2align	1
	.type	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8transfer,@function
_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8transfer:
	addi	sp, sp, -32
	sd	ra, 24(sp)
	sd	s0, 16(sp)
	sd	s1, 8(sp)
	sd	s2, 0(sp)
	mv	s2, a2
	mv	s0, a0
	lhu	a0, 48(a0)
	mv	s1, a1
	beqz	a0, .LBB5_3
	ld	a0, 0(s0)
	sw	zero, 48(a0)
	sw	zero, 64(a0)
	sw	zero, 48(a0)
	lw	a2, 52(a0)
	li	a1, 16
	bltu	a2, a1, .LBB5_3
	sw	a1, 56(a0)
	li	a1, 4
	sw	a1, 60(a0)
	ld	a1, 16(s0)
	srli	a1, a1, 12
	sw	a1, 64(a0)
	ld	a0, 8(s0)
	sh	zero, 256(a0)
	sh	zero, 258(a0)
	sh	zero, 292(a0)
	sh	zero, 294(a0)
	sh	zero, 48(s0)
.LBB5_3:
	mv	a0, s0
	mv	a1, s1
	mv	a2, s2
	call	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7try_one
	zext.b	a1, a0
	li	a0, 2
	beq	a1, a0, .LBB5_10
	lbu	a0, 50(s0)
	bnez	a0, .LBB5_8
	ld	a1, 16(s0)
	ld	a0, 0(s0)
	li	a2, 1
	lui	a3, 8192
	add	a1, a1, a3
	sd	a1, 16(s0)
	sb	a2, 50(s0)
	sw	zero, 48(a0)
	sw	zero, 64(a0)
	sw	zero, 48(a0)
	lw	a3, 52(a0)
	li	a2, 16
	bltu	a3, a2, .LBB5_7
	sw	a2, 56(a0)
	li	a2, 4
	srli	a1, a1, 12
	sw	a2, 60(a0)
	sw	a1, 64(a0)
	ld	a0, 8(s0)
	sh	zero, 256(a0)
	sh	zero, 258(a0)
	sh	zero, 292(a0)
	sh	zero, 294(a0)
	sh	zero, 48(s0)
.LBB5_7:
	mv	a0, s0
	mv	a1, s1
	mv	a2, s2
	call	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk7try_one
	zext.b	a1, a0
	li	a0, 2
	beq	a1, a0, .LBB5_10
.LBB5_8:
	ld	a1, 0(s0)
	sw	zero, 48(a1)
	sw	zero, 64(a1)
	sw	zero, 48(a1)
	lw	a3, 52(a1)
	li	a2, 16
	li	a0, 1
	bltu	a3, a2, .LBB5_10
	sw	a2, 56(a1)
	li	a2, 4
	sw	a2, 60(a1)
	ld	a2, 16(s0)
	srli	a2, a2, 12
	sw	a2, 64(a1)
	ld	a1, 8(s0)
	sh	zero, 256(a1)
	sh	zero, 258(a1)
	sh	zero, 292(a1)
	sh	zero, 294(a1)
	sh	zero, 48(s0)
.LBB5_10:
	ld	ra, 24(sp)
	ld	s0, 16(sp)
	ld	s1, 8(sp)
	ld	s2, 0(sp)
	addi	sp, sp, 32
	ret
.Lfunc_end5:
	.size	_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8transfer, .Lfunc_end5-_RNvMCsHuzOUIiHex_10virtio_blkNtB2_9VirtioBlk8transfer

	.ident	"rustc version 1.98.1 (48a229cea 2026-09-01)"
	.section	".note.GNU-stack","",@progbits
