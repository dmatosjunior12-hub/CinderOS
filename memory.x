/* ============================================================================
 * Mapa de Memória (memory.x) — Microkernel Rust (#![no_std])
 *
 * Configurado por padrão para:
 *   - Alvo Físico: ESP32-C6 (RISC-V RV32IMAC, 512 KB HP SRAM, até 4/8 MB Flash)
 *   - Alvo Simulação: QEMU RISC-V (ajuste o ORIGIN via feature/linker se usar virt)
 *
 * IMPORTANTE (Regras da PMP no RISC-V):
 *   Para usar proteção física de memória (NAPOT - Naturally Aligned Power-Of-Two),
 *   as regiões protegidas devem ter tamanho potência de 2 e alinhamento igual ao
 *   seu próprio tamanho (ex.: 64 KB alinhado em 0x10000).
 * ============================================================================ */

MEMORY
{
    /* Flash mapeada em memória (XIP - Execute In Place) no ESP32-C6 */
    /* Reservando 64 KB para o Kernel e o restante para Servidores/Apps/VFS */
    FLASH_KERNEL (rx)  : ORIGIN = 0x42000000, LENGTH = 64K
    FLASH_USER   (rx)  : ORIGIN = 0x42010000, LENGTH = 1984K

    /* HP SRAM do ESP32-C6 (Total: 512 KB -> 0x40800000 até 0x40880000) */
    /* 1. RAM exclusiva do Microkernel (Modo Machine): 32 KB (Alinhada em 32K) */
    RAM_KERNEL   (rwx) : ORIGIN = 0x40800000, LENGTH = 32K

    /* 2. Memória Compartilhada controlada para buffers IPC / DMA: 32 KB (Alinhada em 32K) */
    RAM_IPC_SHM  (rw)  : ORIGIN = 0x40808000, LENGTH = 32K

    /* 3. Pool de Memória para Tarefas e Servidores de Usuário (User Mode): 384 KB */
    /*    Subdividido em blocos alinhados pela PMP (ex: 64K + 128K + 192K) */
    RAM_USER     (rwx) : ORIGIN = 0x40810000, LENGTH = 384K

    /* 4. Reserva final da SRAM (64 KB) usada pelo bootloader ROM do ESP32-C6 */
    RAM_ROM_RSVD (rw)  : ORIGIN = 0x40870000, LENGTH = 64K
}

/* Símbolos de fronteira exportados para o Kernel configurar a PMP no boot */
_kernel_flash_start = ORIGIN(FLASH_KERNEL);
_kernel_flash_end   = ORIGIN(FLASH_KERNEL) + LENGTH(FLASH_KERNEL);

_user_flash_start   = ORIGIN(FLASH_USER);
_user_flash_end     = ORIGIN(FLASH_USER) + LENGTH(FLASH_USER);

_kernel_ram_start   = ORIGIN(RAM_KERNEL);
_kernel_ram_end     = ORIGIN(RAM_KERNEL) + LENGTH(RAM_KERNEL);

_ipc_shm_start      = ORIGIN(RAM_IPC_SHM);
_ipc_shm_end        = ORIGIN(RAM_IPC_SHM) + LENGTH(RAM_IPC_SHM);

_user_ram_start     = ORIGIN(RAM_USER);
_user_ram_end       = ORIGIN(RAM_USER) + LENGTH(RAM_USER);

/* Pilha principal do Kernel (Machine Mode) no topo de RAM_KERNEL */
_kernel_stack_top   = ORIGIN(RAM_KERNEL) + LENGTH(RAM_KERNEL);

SECTIONS
{
    /* Código e constantes privilegiadas do Microkernel */
    .kernel.text : ALIGN(4)
    {
        KEEP(*(.init));
        KEEP(*(.trap));
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.text .kernel.text.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .text .text.*);
    } > FLASH_KERNEL

    .kernel.rodata : ALIGN(4)
    {
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.rodata .kernel.rodata.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .rodata .rodata.* .srodata .srodata.*);
    } > FLASH_KERNEL

    /* Dados inicializados do Microkernel */
    .kernel.data : ALIGN(4)
    {
        __global_pointer$ = . + 0x800;
        _skernel_data = .;
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.data .kernel.data.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .data .data.* .sdata .sdata.*);
        _ekernel_data = .;
    } > RAM_KERNEL AT > FLASH_KERNEL

    _sikernel_data = LOADADDR(.kernel.data);

    /* Dados não inicializados (BSS) do Microkernel */
    .kernel.bss (NOLOAD) : ALIGN(4)
    {
        _skernel_bss = .;
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .kernel.bss .kernel.bss.*);
        *(EXCLUDE_FILE(*servers_lvgl_server* *servers_vfs_server* *servers_hal_peripherals* *compiler_builtins* *core* *alloc*) .bss .bss.* .sbss .sbss.*);
        *(COMMON);
        _ekernel_bss = .;
    } > RAM_KERNEL

    /* Pilha dedicada do Kernel (Modo Machine) no topo de RAM_KERNEL */
    .kernel.stack (NOLOAD) : ALIGN(16)
    {
        . += 16K;
        _kernel_stack_top = .;
    } > RAM_KERNEL

    /* Fim da área protegida do kernel, alinhado a 4 KiB (grain do PMP). */
    . = ALIGN(4096);
    _kernel_prot_end = .;

    . = ALIGN(4096);
    _suser_start = .;

    /* Código e dados dos Servidores em Espaço de Usuário */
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
        . = ALIGN(4096);
        _euser_text = .;
    } > FLASH_USER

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
    } > FLASH_USER

    /* Pool de Alocação para Stacks e Heaps das Tarefas de Usuário */
    .user.pool (NOLOAD) : ALIGN(4096)
    {
        _suser_pool = .;
        . = . + 64K;
        _euser_pool = .;
    } > RAM_USER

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
    } > RAM_USER

    /* Pilhas de tarefas em modo Usuário */
    .user.stacks (NOLOAD) : ALIGN(4096)
    {
        _suser_stacks = .;
        *(.user.stacks .user.stacks.*);
        . = ALIGN(4096);
        _euser_stacks = .;
    } > RAM_USER
}
