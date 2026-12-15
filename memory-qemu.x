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

ENTRY(_start)

SECTIONS
{
    /* Código e constantes privilegiadas do Microkernel */
    .kernel.text : ALIGN(4)
    {
        KEEP(*(.init));
        KEEP(*(.trap));
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.text .kernel.text.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .text .text.*);
    } > RAM_QEMU

    .kernel.rodata : ALIGN(4)
    {
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.rodata .kernel.rodata.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .rodata .rodata.* .srodata .srodata.*);
    } > RAM_QEMU

    /* Dados inicializados do Microkernel */
    .kernel.data : ALIGN(4)
    {
        __global_pointer$ = . + 0x800;
        _skernel_data = .;
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.data .kernel.data.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .data .data.* .sdata .sdata.*);
        _ekernel_data = .;
    } > RAM_QEMU

    _sikernel_data = LOADADDR(.kernel.data);

    /* Dados não inicializados (BSS) do Microkernel */
    .kernel.bss (NOLOAD) : ALIGN(4)
    {
        _skernel_bss = .;
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.bss .kernel.bss.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .bss .bss.* .sbss .sbss.*);
        *(COMMON);
        _ekernel_bss = .;
    } > RAM_QEMU

    /* Pilha dedicada do Kernel (Machine Mode), abaixo do limite do usuário */
    .kernel.stack (NOLOAD) : ALIGN(16)
    {
        . += 16K;
        _kernel_stack_top = .;
    } > RAM_QEMU

    /* Fim da área protegida do kernel (texto+rodata+data+bss+pilha do kernel),
       alinhado a 4 KiB (grain do PMP). Usado por valid_user_ptr().
       NÃO confundir com _kernel_ram_end (= fim dos 64 MiB no QEMU). */
    . = ALIGN(4096);
    _kernel_prot_end = .;

    /* Código de tarefas em modo Usuário — vem antes de _suser_start para
       garantir _suser_text < _euser_text (região PMP válida). */
    .user.text : ALIGN(16)
    {
        _suser_text = .;
        *compiler_builtins*(.text .text.*);
        *core*(.text .text.*);
        *alloc*(.text .text.*);
        *(.user.text .user.text.*);
        *servers_lvgl_server*(.text .text.*);
        *servers_hal_peripherals*(.text .text.*);
        *servers_vfs_server*(.text .text.*);
        /* Grain PMP = 4 KiB: sem alinhar o topo, a última página parcial
           da seção é negada pelo hardware (pmpaddr trunca p/ baixo). */
        . = ALIGN(4096);
        _euser_text = .;
    } > RAM_QEMU

. = ALIGN(4096);
_suser_start = .;

    /* Dados apenas-leitura de tarefas em modo Usuário */
    .user.rodata : ALIGN(16)
    {
        *(.user.rodata .user.rodata.*);
        *compiler_builtins*(.rodata .rodata.*);
        *core*(.rodata .rodata.*);
        *alloc*(.rodata .rodata.*);
        *servers_lvgl_server*(.rodata .rodata.*);
        *servers_hal_peripherals*(.rodata .rodata.*);
        *servers_vfs_server*(.rodata .rodata.*);
        . = ALIGN(4096);
        _euser_rodata = .;
    } > RAM_QEMU

    .user.bss (NOLOAD) : ALIGN(4096)
    {
        _suser_bss = .;
        /* SHARED: runtime/libs usados por qualquer tarefa (padrao do
           add_task: tarefas genericas/spawned e o shim FreeRTOS). */
        _suser_bss_shared = .;
        *(.user.bss.shared .user.bss.shared.*);
        *compiler_builtins*(.bss .bss.* .sbss .sbss.*);
        *core*(.bss .bss.* .sbss .sbss.*);
        *alloc*(.bss .bss.* .sbss .sbss.*);
        *servers_hal_peripherals*(.bss .bss.* .sbss .sbss.*);
        *servers_js_runtime_server*(.bss .bss.* .sbss .sbss.*);
        *servers_elf_loader*(.bss .bss.* .sbss .sbss.*);
        *servers_net_server*(.bss .bss.* .sbss .sbss.*);
        *user_shell*(.bss .bss.* .sbss .sbss.*);
        *freertos_shim*(.bss .bss.* .sbss .sbss.*);
        . = ALIGN(4096);
        _euser_bss_shared = .;
        /* VFS: FILES/OPEN_FILES/FILE_COUNT — somente a tarefa vfs. */
        _suser_bss_vfs = .;
        *(.user.bss.vfs .user.bss.vfs.*);
        . = ALIGN(4096);
        _euser_bss_vfs = .;
        /* LVGL: FRAMEBUFFER — somente a tarefa lvgl. */
        _suser_bss_lvgl = .;
        *(.user.bss.lvgl .user.bss.lvgl.*);
        . = ALIGN(4096);
        _euser_bss_lvgl = .;
        _euser_bss = .;
    } > RAM_QEMU

    /* Pilhas de tarefas em modo Usuário */
    .user.stacks (NOLOAD) : ALIGN(4096)
    {
        _suser_stacks = .;
        *(.user.stacks .user.stacks.*);
        . = ALIGN(4096);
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
