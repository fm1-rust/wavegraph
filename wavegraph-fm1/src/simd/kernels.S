/* Sum two independent Q23 frames per iteration. The two Q23 inputs
   fit each 32-bit accumulator. Clip once to the Q23 output range. */
.section .text.wavegraph_mix_q23_pairs,"ax",@progbits
.p2align 1
.global wavegraph_mix_q23_pairs
.hidden wavegraph_mix_q23_pairs
.type wavegraph_mix_q23_pairs,@function
wavegraph_mix_q23_pairs:
    [--sp] = {r11-r4}
    r8 = -8388608
    r9 = 8388607
    r10 = 16
1:  r11 = umin(r3, r10)
    r3 -= r11
    rep r11 {
        r5_r4 = d[r1++=8]
        r7_r6 = d[r2++=8]
        r5_r4 = r5,r4 +|+ r7,r6 (ssat)
        r4 = smax(r4, r8)
        r5 = smax(r5, r8)
        r4 = smin(r4, r9)
        r5 = smin(r5, r9)
        d[r0++=8] = r5_r4
    }
    if (r3 != 0) goto 1b
    {r11-r4} = [sp++]
    rts
.size wavegraph_mix_q23_pairs, .-wavegraph_mix_q23_pairs

/* Add the side signal to the left return and subtract
   it from the right. Preserve independent signed saturation in both lanes. */
.section .text.wavegraph_add_side,"ax",@progbits
.p2align 1
.global wavegraph_add_side
.hidden wavegraph_add_side
.type wavegraph_add_side,@function
wavegraph_add_side:
    [--sp] = {r9-r4}
    r8 = 16
1:  r9 = umin(r2, r8)
    r2 -= r9
    rep r9 {
        r6 = [r1++=4]
        r6 <<= r3
        r7 = -r6
        r5_r4 = d[r0+0]
        r5_r4 = r5,r4 +|+ r7,r6 (ssat)
        d[r0++=8] = r5_r4
    }
    if (r2 != 0) goto 1b
    {r9-r4} = [sp++]
    rts
.size wavegraph_add_side, .-wavegraph_add_side

/* The optional master trim is a Q7 gain of 64. A signed right shift gives
   the same rounding for negative odd samples. Pair transfers span two frames. */
.section .text.wavegraph_half_q23_pairs,"ax",@progbits
.p2align 1
.global wavegraph_half_q23_pairs
.hidden wavegraph_half_q23_pairs
.type wavegraph_half_q23_pairs,@function
wavegraph_half_q23_pairs:
    [--sp] = {r6-r4}
    r3 = 16
1:  r6 = umin(r2, r3)
    r2 -= r6
    rep r6 {
        r5_r4 = d[r1++=8]
        r4 = r4 >>> 1
        r5 = r5 >>> 1
        d[r0++=8] = r5_r4
    }
    if (r2 != 0) goto 1b
    {r6-r4} = [sp++]
    rts
.size wavegraph_half_q23_pairs, .-wavegraph_half_q23_pairs
