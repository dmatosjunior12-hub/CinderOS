/* ============================================================================
 * Mapa de Memória para QEMU virt (RISC-V)
 *
 * QEMU virt: RAM começa em 0x8000_0000, sem Flash mapeada.
 * O ELF é carregado diretamente na RAM pelo QEMU.
 * ============================================================================ */

MEMORY
{
    /* QEMU virt: RAM em 0x8000_0000 */
    RAM_QEMU   (rwx) : ORIGIN = 0x80000000, LENGTH = 64M
}

/* Símbolos de fronteira */
_kernel_ram_start   = ORIGIN(RAM_QEMU);
_kernel_ram_end     = ORIGIN(RAM_QEMU) + LENGTH(RAM_QEMU);

/* Pilha principal do Kernel (Machine Mode) no topo da RAM */
_kernel_stack_top   = ORIGIN(RAM_QEMU) + LENGTH(RAM_QEMU);

ENTRY(_start)

SECTIONS
{
    /* Código e constantes privilegiadas do Microkernel */
    .kernel.text : ALIGN(4)
    {
        KEEP(*(.init));
        KEEP(*(.trap));
        *(.kernel.text .kernel.text.*);
        *(.text .text.*);
    } > RAM_QEMU

    .kernel.rodata : ALIGN(4)
    {
        *(.kernel.rodata .kernel.rodata.*);
        *(.rodata .rodata.*);
        *(.srodata .srodata.*);
    } > RAM_QEMU

    /* Dados inicializados do Microkernel */
    .kernel.data : ALIGN(4)
    {
        __global_pointer$ = . + 0x800;
        _skernel_data = .;
        *(.kernel.data .kernel.data.*);
        *(.data .data.*);
        *(.sdata .sdata.*);
        _ekernel_data = .;
    } > RAM_QEMU

    _sikernel_data = LOADADDR(.kernel.data);

    /* Dados não inicializados (BSS) do Microkernel */
    .kernel.bss (NOLOAD) : ALIGN(4)
    {
        _skernel_bss = .;
        *(.kernel.bss .kernel.bss.*);
        *(.bss .bss.*);
        *(.sbss .sbss.*);
        *(COMMON);
        _ekernel_bss = .;
    } > RAM_QEMU

    /* Código de tarefas em modo Usuário */
    .user.text : ALIGN(16)
    {
        *(.user.text .user.text.*);
    } > RAM_QEMU

    /* Pilhas de tarefas em modo Usuário */
    .user.stacks (NOLOAD) : ALIGN(16)
    {
        _suser_stacks = .;
        *(.user.stacks .user.stacks.*);
        _euser_stacks = .;
    } > RAM_QEMU

    /* Pool de Alocação para Stacks e Heaps das Tarefas de Usuário */
    .user.pool (NOLOAD) : ALIGN(4096)
    {
        _suser_pool = .;
        . = . + 32M;
        _euser_pool = .;
    } > RAM_QEMU
}
