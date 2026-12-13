# trap.S - ponto de entrada de trap RISC-V (modo Máquina).
#
# Salva os registradores de propósito geral no frame da tarefa atual,
# chama `trap_handler` (Rust) que decide a próxima tarefa, restaura o
# contexto e executa `mret`.
#
# O frame tem 30 registradores (128 bytes, alinhado a 16 para o ABI).
# A seção `.trap` é referenciada pelo linker script `memory.x` via
# KEEP(*(.trap)).

.macro SAVE_GPREGS
    addi sp, sp, -32 * 4
    sw ra,  0 * 4(sp)
    sw gp,  1 * 4(sp)
    sw tp,  2 * 4(sp)
    sw t0,  3 * 4(sp)
    sw t1,  4 * 4(sp)
    sw t2,  5 * 4(sp)
    sw s0,  6 * 4(sp)
    sw s1,  7 * 4(sp)
    sw a0,  8 * 4(sp)
    sw a1,  9 * 4(sp)
    sw a2, 10 * 4(sp)
    sw a3, 11 * 4(sp)
    sw a4, 12 * 4(sp)
    sw a5, 13 * 4(sp)
    sw a6, 14 * 4(sp)
    sw a7, 15 * 4(sp)
    sw s2, 16 * 4(sp)
    sw s3, 17 * 4(sp)
    sw s4, 18 * 4(sp)
    sw s5, 19 * 4(sp)
    sw s6, 20 * 4(sp)
    sw s7, 21 * 4(sp)
    sw s8, 22 * 4(sp)
    sw s9, 23 * 4(sp)
    sw s10, 24 * 4(sp)
    sw s11, 25 * 4(sp)
    sw t3, 26 * 4(sp)
    sw t4, 27 * 4(sp)
    sw t5, 28 * 4(sp)
    sw t6, 29 * 4(sp)
.endm

.macro LOAD_GPREGS
    lw ra,  0 * 4(sp)
    lw gp,  1 * 4(sp)
    lw tp,  2 * 4(sp)
    lw t0,  3 * 4(sp)
    lw t1,  4 * 4(sp)
    lw t2,  5 * 4(sp)
    lw s0,  6 * 4(sp)
    lw s1,  7 * 4(sp)
    lw a0,  8 * 4(sp)
    lw a1,  9 * 4(sp)
    lw a2, 10 * 4(sp)
    lw a3, 11 * 4(sp)
    lw a4, 12 * 4(sp)
    lw a5, 13 * 4(sp)
    lw a6, 14 * 4(sp)
    lw a7, 15 * 4(sp)
    lw s2, 16 * 4(sp)
    lw s3, 17 * 4(sp)
    lw s4, 18 * 4(sp)
    lw s5, 19 * 4(sp)
    lw s6, 20 * 4(sp)
    lw s7, 21 * 4(sp)
    lw s8, 22 * 4(sp)
    lw s9, 23 * 4(sp)
    lw s10, 24 * 4(sp)
    lw s11, 25 * 4(sp)
    lw t3, 26 * 4(sp)
    lw t4, 27 * 4(sp)
    lw t5, 28 * 4(sp)
    lw t6, 29 * 4(sp)
    lw t7, 30 * 4(sp)
    lw t8, 31 * 4(sp)
.endm

.section .trap, "ax", @progbits
.align 4
.global trap_entry
.type trap_entry, @function
trap_entry:
    # Frame da tarefa interrompida primeiro (preserva a0..a7 originais).
    SAVE_GPREGS

    csrr a0, mcause
    csrr a1, mepc
    mv   a2, sp            # tf_sp: início do frame (sp atualizado)
    # Argumentos do syscall salvos no frame: a7=número, a0-a2=args.
    lw   a3, 15 * 4(sp)    # syscall number
    lw   a4,  8 * 4(sp)    # arg0
    lw   a5,  9 * 4(sp)    # arg1
    lw   a6, 10 * 4(sp)    # arg2

    mv   s0, a0            # s0 = mcause (callee-saved, sobrevive à call)
    call trap_handler      # a0 = novo stack pointer a restaurar

    # Avança mepc após ecall para o mret não reexecutar a mesma instrução.
    # Interrupções não avançam mepc (queremos reexecutar a instrução
    # interrompida). No esqueleto roda em M-mode, logo ecall => cause 11.
    bltz s0, 1f            # se mcause negativo (bit de interrupção), pula
    li    t1, 11
    bne   s0, t1, 1f       # não é ecall de M-mode, pula
    csrr  t0, mepc
    addi  t0, t0, 4        # mepc += 4 (pula o ecall)
    csrw  mepc, t0
1:

    mv   sp, a0
    LOAD_GPREGS
    addi sp, sp, 32 * 4
    # Restaura mepc da próxima tarefa antes do mret.
    la t0, NEXT_MEPC
    lw t0, 0(t0)
    csrw mepc, t0
    mret
.size trap_entry, . - trap_entry
