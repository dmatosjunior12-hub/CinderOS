//! elf-loader — carregador dinâmico de binários `.elf` (Tactility).
//!
//! Carrega arquivos `.elf` (ELF32) armazenados no `vfs-server`, aplica
//! relocações, resolve símbolos contra o `freertos-shim` e `lvgl-server`, e
//! cria a tarefa do aplicativo com proteção PMP isolada. O carregamento real
//! depende de hardware/PMP (stubs nesta compilação).

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult};

/// Operação do carregador ELF transportada no payload de uma `IpcMessage`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElfOp {
    /// Carrega um arquivo `.elf` do VFS e prepara a tarefa.
    Load = 1,
    /// Resolve símbolos externos do aplicativo carregado.
    Resolve = 2,
    /// Inicia a execução da tarefa carregada.
    Start = 3,
    /// Descarga a tarefa e libera memória alocada.
    Unload = 4,
}

/// Resultado de uma operação do carregador ELF.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElfResult {
    Ok = 0,
    NotReady = 1, // servidor/estrutura não disponível ainda
    Denied = 2,   // sem permissão PMP para o arquivo
    NotFound = 3, // arquivo `.elf` não encontrado
    Invalid = 4,  // arquivo `.elf` inválido ou corrompido
}

/// Requisição de carregamento ELF (cabeça do payload da `IpcMessage`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct ElfReq {
    pub op: ElfOp,
    pub arg0: usize, // handle do arquivo / tarefa / símbolo
    pub arg1: usize, // tamanho / offset / flags
    pub arg2: usize, // tempo de espera / endereço
}

/// Handler de uma mensagem IPC destinada ao carregador ELF.
/// Em produção lê o `.elf` via `vfs-server`, aplica relocações e cria a tarefa.
pub fn handle_ipc(_msg: &IpcMessage) -> KernelResult<IpcMessage> {
    Err(KernelError::NotReady) // sem servidor ELF vinculado ainda
}

/// Carrega um arquivo `.elf` via IPC do VFS (stub).
pub fn elf_load(_path: &str) -> KernelResult<usize> {
    Err(KernelError::NotReady) // shortcut: ligar ao vfs-server para ler o arquivo
}

/// Aplica relocações `R_RISCV_*` / `R_ARM_*` (stub).
pub fn elf_relocate(_handle: usize) -> KernelResult<ElfResult> {
    Err(KernelError::NotReady) // shortcut: processar tabela de relocações
}

/// Resolve símbolos externos contra `freertos-shim` e `lvgl-server` (stub).
pub fn elf_resolve_symbols(_handle: usize) -> KernelResult<ElfResult> {
    Err(KernelError::NotReady) // shortcut: resolver contra tabela de símbolos exportados
}

/// Cria a tarefa com proteção PMP isolada (stub).
pub fn elf_create_task(_handle: usize, _entry: usize) -> KernelResult<usize> {
    Err(KernelError::NotReady) // shortcut: add_task + configure_pmp por tarefa
}

/// Descarga a tarefa e libera memória (stub).
pub fn elf_unload(_handle: usize) -> KernelResult<()> {
    Err(KernelError::NotReady) // shortcut: liberar blocos PMP alocados
}

// ---------------------------------------------------------------------------
// Estruturas ELF32
// ---------------------------------------------------------------------------

/// Número mágico ELF.
pub const ELF_MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];

/// Tipos de máquina ELF.
pub const EM_NONE: u32 = 0;
pub const EM_M32: u32 = 1;
pub const EM_SPARC: u32 = 2;
pub const EM_386: u32 = 3;
pub const EM_68K: u32 = 4;
pub const EM_88K: u32 = 5;
pub const EM_860: u32 = 7;
pub const EM_MIPS: u32 = 8;
pub const EM_MIPS_RS3_LE: u32 = 10;
pub const EM_PARISC: u32 = 15;
pub const EM_SPARC32PLUS: u32 = 18;
pub const EM_PPC: u32 = 20;
pub const EM_PPC64: u32 = 21;
pub const EM_S390: u32 = 22;
pub const EM_ARM: u32 = 40;
pub const EM_SH: u32 = 42;
pub const EM_SPARCV9: u32 = 43;
pub const EM_IA_64: u32 = 50;
pub const EM_X86_64: u32 = 62;
pub const EM_AARCH64: u32 = 183;
pub const EM_RISCV: u32 = 243;

/// Tipos de seção ELF.
pub const SHT_NULL: u32 = 0;
pub const SHT_PROGBITS: u32 = 1;
pub const SHT_SYMTAB: u32 = 2;
pub const SHT_STRTAB: u32 = 3;
pub const SHT_RELA: u32 = 4;
pub const SHT_HASH: u32 = 5;
pub const SHT_DYNAMIC: u32 = 6;
pub const SHT_NOTE: u32 = 7;
pub const SHT_NOBITS: u32 = 8;
pub const SHT_REL: u32 = 9;
pub const SHT_SHLIB: u32 = 10;
pub const SHT_DYNSYM: u32 = 11;

/// Tipos de segmento ELF.
pub const PT_NULL: u32 = 0;
pub const PT_LOAD: u32 = 1;
pub const PT_DYNAMIC: u32 = 2;
pub const PT_INTERP: u32 = 3;
pub const PT_NOTE: u32 = 4;
pub const PT_SHLIB: u32 = 5;
pub const PT_PHDR: u32 = 6;
pub const PT_TLS: u32 = 7;

/// Flags de segmento ELF.
pub const PF_X: u32 = 1;
pub const PF_W: u32 = 2;
pub const PF_R: u32 = 4;

/// Tipos de relocação RISC-V (psABI).
pub const R_RISCV_NONE: u32 = 0;
pub const R_RISCV_32: u32 = 1;
pub const R_RISCV_64: u32 = 2;
pub const R_RISCV_RELATIVE: u32 = 3;
pub const R_RISCV_COPY: u32 = 4;
pub const R_RISCV_JUMP_SLOT: u32 = 5;
pub const R_RISCV_TLS_DTPMOD32: u32 = 6;
pub const R_RISCV_TLS_DTPREL32: u32 = 8;
pub const R_RISCV_TLS_TPREL32: u32 = 10;
pub const R_RISCV_BRANCH: u32 = 16;
pub const R_RISCV_JAL: u32 = 17;
pub const R_RISCV_CALL: u32 = 18;
pub const R_RISCV_PCREL_HI20: u32 = 23;
pub const R_RISCV_PCREL_LO12_I: u32 = 24;
pub const R_RISCV_PCREL_LO12_S: u32 = 25;

/// Tipos de relocação ARM.
pub const R_ARM_NONE: u32 = 0;
pub const R_ARM_ABS32: u32 = 2;
pub const R_ARM_REL32: u32 = 3;
pub const R_ARM_RELATIVE: u32 = 23;

/// Cabeçalho ELF32.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Elf32_Ehdr {
    pub e_ident: [u8; 16],
    pub e_type: u16,
    pub e_machine: u16,
    pub e_version: u32,
    pub e_entry: u32,
    pub e_phoff: u32,
    pub e_shoff: u32,
    pub e_flags: u32,
    pub e_ehsize: u16,
    pub e_phentsize: u16,
    pub e_phnum: u16,
    pub e_shentsize: u16,
    pub e_shnum: u16,
    pub e_shstrndx: u16,
}

/// Cabeçalho de seção de programa ELF32.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Elf32_Phdr {
    pub p_type: u32,
    pub p_offset: u32,
    pub p_vaddr: u32,
    pub p_paddr: u32,
    pub p_filesz: u32,
    pub p_memsz: u32,
    pub p_flags: u32,
    pub p_align: u32,
}

/// Cabeçalho de seção ELF32.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Elf32_Shdr {
    pub sh_name: u32,
    pub sh_type: u32,
    pub sh_flags: u32,
    pub sh_addr: u32,
    pub sh_offset: u32,
    pub sh_size: u32,
    pub sh_link: u32,
    pub sh_info: u32,
    pub sh_addralign: u32,
    pub sh_entsize: u32,
}

/// Símbolo ELF32.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Elf32_Sym {
    pub st_name: u32,
    pub st_value: u32,
    pub st_size: u32,
    pub st_info: u8,
    pub st_other: u8,
    pub st_shndx: u16,
}

/// Entrada de relocação ELF32 (sem addendo).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Elf32_Rel {
    pub r_offset: u32,
    pub r_info: u32,
}

/// Entrada de relocação ELF32 (com addendo).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Elf32_Rela {
    pub r_offset: u32,
    pub r_info: u32,
    pub r_addend: i32,
}
