# trap.S - ponto de entrada de trap RISC-V (modo Máquina).
#
# Usa mscratch para alternar entre a pilha do usuário (sp) e a pilha do kernel
# (mscratch). Ao entrar no trap: csrrw sp, mscratch, sp troca sp (usuário)
# com mscratch (kernel), salvando o sp do usuário em mscratch. Os registradores
# são salvos na pilha do kernel. Antes do mret, restaura o sp do usuário do
# frame (slot 30) e devolve o sp do kernel para mscratch.
#
# O frame tem 31 palavras (124 bytes, alocado 128 para alinhamento ABI):
# slots 0-29 = 30 GPRs (ra, gp, tp, t0-t2, s0-s1, a0-a7, s2-s11, t3-t6),
# slot 30    = sp do usuário (salvo de mscratch na entrada).
#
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
.endm

.section .trap, "ax", @progbits
.align 4
.global trap_entry
.type trap_entry, @function
trap_entry:
    # Troca para a pilha do kernel: sp = mscratch (sp do kernel), mscratch = sp antigo (usuário).
    csrrw sp, mscratch, sp

    # Salva os 30 GPRs na pilha do kernel (sp agora aponta para ela).
    SAVE_GPREGS

    # Salva o sp do usuário (mscratch) no slot 30 do frame.
    csrr t0, mscratch      # t0 = sp do usuário (mscratch, já salvo em SAVE_GPREGS)
    sw   t0, 30 * 4(sp)    # salva no slot 30

    # Argumentos para trap_handler: mcause, mepc, tf_sp, syscall_num, arg0, arg1, arg2.
    csrr a0, mcause
    csrr a1, mepc
    mv   a2, sp            # tf_sp: início do frame na pilha do kernel
    lw   a3, 15 * 4(sp)    # syscall number (a7 foi salvo no slot 15)
    lw   a4,  8 * 4(sp)    # arg0 (a0 no slot 8)
    lw   a5,  9 * 4(sp)    # arg1 (a1 no slot 9)
    lw   a6, 10 * 4(sp)    # arg2 (a2 no slot 10)

    mv   s0, a0            # s0 = mcause (callee-saved, sobrevive à call)
    call trap_handler      # a0 = endereço do frame na pilha do kernel (igual a tf_sp)

    mv   sp, a0            # sp = frame da próxima tarefa na pilha do kernel
    # Restaura mepc da próxima tarefa ANTES de restaurar registradores
    # (não destrói t0 que LOAD_GPREGS vai restaurar).
    la t0, NEXT_MEPC
    lw t0, 0(t0)
    csrw mepc, t0
    LOAD_GPREGS            # carrega 30 GPRs do frame da próxima tarefa
    lw   t0, 30 * 4(sp)    # t0 = sp do usuário da próxima tarefa (slot 30)
    addi sp, sp, 32 * 4    # desaloca o frame: sp volta ao topo da pilha do kernel
    csrw  mscratch, sp     # mscratch = sp do kernel (para a próxima entrada de trap)
    mv    sp, t0           # sp = sp do usuário da próxima tarefa
    mret
.size trap_entry, . - trap_entry
