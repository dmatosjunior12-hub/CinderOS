//! vfs-server — servidor de sistema de arquivos virtual em espaço de usuário.
//!
//! Implementa um filesystem em memória (RAMFS) para testes no QEMU, sem
//! depender de hardware de flash físico. Quando houver suporte a LittleFS/
//! FAT32, basta substituir o backend de armazenamento mantendo a interface IPC.

#![no_std]

use syscall_abi::{IpcMessage, KernelError, KernelResult, Syscall};

/// Número máximo de arquivos no filesystem.
const MAX_FILES: usize = 16;
/// Número máximo de descritores abertos simultâneos.
const MAX_OPEN_FILES: usize = 8;
/// Tamanho máximo de cada arquivo (bytes).
const MAX_FILE_SIZE: usize = 4096;

/// Operação de VFS transportada no payload de uma `IpcMessage`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VfsOp {
    Open = 1,
    Read = 2,
    Write = 3,
    Stat = 4,
    Readdir = 5,
    Close = 6,
}

/// Resultado de uma operação de VFS.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VfsResult {
    Ok = 0,
    NotReady = 1, // storage/PMP não disponível ainda
    Denied = 2,   // sem permissão PMP para o caminho
    NotFound = 3,
}

/// Requisição de VFS (cabeça do payload da `IpcMessage`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VfsReq {
    pub op: VfsOp,
    pub arg0: usize, // fd / flags / handle
    pub arg1: usize, // tamanho / offset / len
    pub arg2: usize, // modo / tempo de espera
}

/// Resposta de VFS (cabeça do payload de retorno da `IpcMessage`).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VfsResp {
    pub result: VfsResult,
    pub arg0: usize, // fd / tamanho / offset
    pub arg1: usize, // valor secundário
}

/// Entrada de um arquivo no filesystem em memória.
#[derive(Debug, Clone, Copy)]
struct FileEntry {
    name: [u8; 32],
    data: [u8; MAX_FILE_SIZE],
    size: usize,
    is_dir: bool,
}

/// Descritor de arquivo aberto.
#[derive(Debug, Clone, Copy)]
struct OpenFile {
    file_index: usize, // índice em FILES, ou USIZE_MAX se livre
    offset: usize,
    owner: usize, // PID do dono do fd (apenas ele pode ler/escrever/fechar)
}

/// Tabela estática de arquivos (RAMFS).
#[link_section = ".user.bss.vfs"]
static mut FILES: [FileEntry; MAX_FILES] = unsafe { core::mem::zeroed() };
/// Tabela de descritores abertos.
#[link_section = ".user.bss.vfs"]
static mut OPEN_FILES: [OpenFile; MAX_OPEN_FILES] = unsafe { core::mem::zeroed() };
/// Número de arquivos registrados.
#[link_section = ".user.bss.vfs"]
static mut FILE_COUNT: usize = 0;

// Literais b"..." puros vão para .rodata.str1.1 e, sob LTO fat,
// podem cair em .kernel.rodata (negado em U-mode). Arrays com
// link_section explícito garantem .user.rodata (região PMP RX).
#[link_section = ".user.rodata"]
static HELLO_NAME: [u8; 9] = *b"hello.txt";
#[link_section = ".user.rodata"]
static HELLO_CONTENT: [u8; 51] = *b"Ola, CinderOS! Este eh um arquivo de teste no VFS.\n";
#[link_section = ".user.rodata"]
static CONFIG_NAME: [u8; 10] = *b"config.txt";
#[link_section = ".user.rodata"]
static CONFIG_CONTENT: [u8; 40] = *b"versao=0.1.0\narquitetura=riscv32\nfase=4\n";

/// Inicializa o RAMFS com arquivos de exemplo.
fn ramfs_init() {
    unsafe {
        FILE_COUNT = 0;
        for f in OPEN_FILES.iter_mut() {
            f.file_index = usize::MAX;
            f.offset = 0;
            f.owner = 0;
        }

        // Arquivo de texto de exemplo.
        add_file(&HELLO_NAME, &HELLO_CONTENT);
        // Arquivo de configuração.
        add_file(&CONFIG_NAME, &CONFIG_CONTENT);
        // Diretório raiz (implícito).
    }
}

/// Registra um arquivo no RAMFS.
#[link_section = ".user.text"]
fn add_file(name: &[u8], content: &[u8]) {
    unsafe {
        if FILE_COUNT >= MAX_FILES {
            return;
        }
        let idx = FILE_COUNT;
        let entry = &mut *(FILES.as_mut_ptr().add(idx));
        entry.size = content.len().min(MAX_FILE_SIZE);
        entry.is_dir = false;
        // Copia nome.
        let n = name.len().min(31);
        for i in 0..n {
            *entry.name.as_mut_ptr().add(i) = *name.as_ptr().add(i);
        }
        *entry.name.as_mut_ptr().add(n) = 0; // terminador nulo
        // Copia conteúdo.
        for i in 0..entry.size {
            *entry.data.as_mut_ptr().add(i) = *content.as_ptr().add(i);
        }
        FILE_COUNT += 1;
    }
}

/// Encontra um arquivo pelo nome. Retorna o índice ou USIZE_MAX se não encontrado.
#[allow(dead_code)] // usado futuramente quando Open/Stat receberem a string no payload
fn find_file(name: &[u8]) -> usize {
    unsafe {
        for i in 0..FILE_COUNT {
            let entry = &*(FILES.as_ptr().add(i));
            // Compara nome até o terminador nulo ou 32 bytes.
            let mut match_len = 0;
            while match_len < 32
                && *entry.name.as_ptr().add(match_len) != 0
                && match_len < name.len()
            {
                if *entry.name.as_ptr().add(match_len) != *name.as_ptr().add(match_len) {
                    break;
                }
                match_len += 1;
            }
            // Deve corresponder exatamente (nome completo + terminador nulo).
            if match_len == name.len()
                && match_len < 32
                && *entry.name.as_ptr().add(match_len) == 0
            {
                return i;
            }
        }
        usize::MAX
    }
}

/// Aloca um descritor de arquivo livre. Retorna o índice ou USIZE_MAX.
fn alloc_fd() -> usize {
    unsafe {
        for i in 0..MAX_OPEN_FILES {
            if (&*(OPEN_FILES.as_ptr().add(i))).file_index == usize::MAX {
                return i;
            }
        }
        usize::MAX
    }
}

/// Libera um descritor de arquivo.
fn free_fd(fd: usize) {
    if fd < MAX_OPEN_FILES {
        unsafe {
            let of = &mut *(OPEN_FILES.as_mut_ptr().add(fd));
            of.file_index = usize::MAX;
            of.offset = 0;
            of.owner = 0;
        }
    }
}

/// Invoca uma syscall via `ecall`. `a7` = número, `a0..a2` = argumentos;
/// o retorno vem em `a0`.
unsafe fn syscall(n: Syscall, a0: usize, a1: usize, a2: usize) -> usize {
    #[cfg(target_arch = "riscv32")]
    {
        let ret: usize;
        core::arch::asm!(
            "ecall",
            in("a7") n as usize,
            in("a0") a0,
            in("a1") a1,
            in("a2") a2,
            lateout("a0") ret,
            options(nostack),
        );
        ret
    }
    #[cfg(not(target_arch = "riscv32"))]
    {
        // Em host, ecall nao existe; retorna 0 (NotReady) para nao travar testes.
        let _ = (n, a0, a1, a2);
        0
    }
}

/// Abre um arquivo. `path` aponta para uma string terminada em zero na memória do chamador.
/// Como não temos acesso direto à memória do chamador, usamos `arg0` como ponteiro para
/// o caminho (validado pelo PMP pelo kernel se necessário).
fn vfs_open(_path_ptr: usize, _flags: u32, owner: usize) -> KernelResult<usize> {
    // Nesta implementação simplificada, não fazemos cópia do caminho do chamador.
    // Em produção, validaríamos o ponteiro com PMP e copiaríamos o caminho.
    // Aqui, usamos arg1 como índice direto do arquivo (0 = hello.txt, 1 = config.txt).
    let file_idx = _arg0_to_file_index(_path_ptr);
    if file_idx == usize::MAX {
        return Err(KernelError::InvalidTask);
    }
    let fd = alloc_fd();
    if fd == usize::MAX {
        return Err(KernelError::NoMem);
    }
    unsafe {
        let of = &mut *(OPEN_FILES.as_mut_ptr().add(fd));
        of.file_index = file_idx;
        of.offset = 0;
        of.owner = owner;
    }
    Ok(fd)
}

/// Converte um índice direto para índice de arquivo (método simplificado para teste).
fn _arg0_to_file_index(idx: usize) -> usize {
    if idx < unsafe { FILE_COUNT } {
        idx
    } else {
        usize::MAX
    }
}

/// Lê bytes de um arquivo aberto.
fn vfs_read(fd: usize, buf: &mut [u8], owner: usize) -> KernelResult<usize> {
    if fd >= MAX_OPEN_FILES {
        return Err(KernelError::InvalidTask);
    }
    unsafe {
        let of = &*(OPEN_FILES.as_ptr().add(fd));
        if of.file_index == usize::MAX || of.owner != owner {
            return Err(KernelError::InvalidTask);
        }
        let entry = &*(FILES.as_ptr().add(of.file_index));
        let remaining = entry.size.saturating_sub(of.offset);
        let copy_len = buf.len().min(remaining);
        for i in 0..copy_len {
            *buf.as_mut_ptr().add(i) = *entry.data.as_ptr().add(of.offset + i);
        }
        // Atualiza offset (precisamos de mutable access, então usamos um bloco separado).
        let of_mut = &mut *(OPEN_FILES.as_mut_ptr().add(fd));
        of_mut.offset += copy_len;
        Ok(copy_len)
    }
}

/// Escreve bytes em um arquivo aberto.
fn vfs_write(fd: usize, buf: &[u8], owner: usize) -> KernelResult<usize> {
    if fd >= MAX_OPEN_FILES {
        return Err(KernelError::InvalidTask);
    }
    unsafe {
        let of = &*(OPEN_FILES.as_ptr().add(fd));
        if of.file_index == usize::MAX || of.owner != owner {
            return Err(KernelError::InvalidTask);
        }
        let entry = &mut *(FILES.as_mut_ptr().add(of.file_index));
        let available = MAX_FILE_SIZE.saturating_sub(of.offset);
        let copy_len = buf.len().min(available);
        for i in 0..copy_len {
            *entry.data.as_mut_ptr().add(of.offset + i) = *buf.as_ptr().add(i);
        }
        if of.offset + copy_len > entry.size {
            entry.size = of.offset + copy_len;
        }
        let of_mut = &mut *(OPEN_FILES.as_mut_ptr().add(fd));
        of_mut.offset += copy_len;
        Ok(copy_len)
    }
}

/// Estatística de um arquivo/diretório por índice.
fn vfs_stat(idx: usize) -> KernelResult<VfsStat> {
    if idx >= unsafe { FILE_COUNT } {
        return Err(KernelError::InvalidTask);
    }
    unsafe {
        let entry = &*(FILES.as_ptr().add(idx));
        Ok(VfsStat {
            size: entry.size,
            is_dir: entry.is_dir as u8,
            flags: 0,
        })
    }
}

/// Lista entradas de um diretório.
fn vfs_readdir(_path: &[u8]) -> KernelResult<VfsDirEntry> {
    // Retorna a próxima entrada do diretório raiz (simplificado).
    // Em produção, manteria um estado de iteração por fd.
    Err(KernelError::NotReady)
}

/// Fecha um arquivo aberto.
fn vfs_close(fd: usize, owner: usize) -> KernelResult<()> {
    if fd >= MAX_OPEN_FILES {
        return Err(KernelError::InvalidTask);
    }
    unsafe {
        let of = &*(OPEN_FILES.as_ptr().add(fd));
        if of.file_index == usize::MAX || of.owner != owner {
            return Err(KernelError::InvalidTask);
        }
        free_fd(fd);
    }
    Ok(())
}

/// Stat de arquivo/diretório.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VfsStat {
    pub size: usize,
    pub is_dir: u8,
    pub flags: u32,
}

/// Entrada de diretório.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct VfsDirEntry {
    pub name: [u8; 32],
    pub is_dir: u8,
}

/// Handler de uma mensagem IPC destinada ao servidor de VFS.
pub fn handle_ipc(msg: &IpcMessage) -> KernelResult<IpcMessage> {
    // O payload vem de outra tarefa: NUNCA decodificá-lo como VfsReq/VfsOp, pois
    // um byte de op inválido cria discriminante de enum inválido (UB em Rust).
    // Layout repr(C): op@0, arg0@Nb, arg1@2Nb, arg2@3Nb (N = size_of::<usize>()).
    let sz = core::mem::size_of::<usize>();
    let rd = |off: usize| unsafe {
        core::ptr::read_unaligned(msg.payload.as_ptr().add(off) as *const usize)
    };
    let (op, arg0, arg1, _arg2) = (msg.payload[0], rd(sz), rd(2 * sz), rd(3 * sz));

    // Buffer para dados inline de Read (depois do header VfsResp na resposta).
    let mut data = [0u8; 64];
    let mut data_len = 0usize;

    let resp = match op {
        1 /*Open*/ => {
            // arg0 = ponteiro do caminho (não usamos diretamente, usamos arg1 como índice)
            // msg.src = dono do fd
            match vfs_open(arg1 as _, 0, msg.src) {
                Ok(fd) => VfsResp {
                    result: VfsResult::Ok,
                    arg0: fd,
                    arg1: 0,
                },
                Err(e) => VfsResp {
                    result: VfsResult::NotFound,
                    arg0: e as usize,
                    arg1: 0,
                },
            }
        }
        2 /*Read*/ => {
            // arg0 = fd, arg1 = comprimento
            // Devolve os bytes APÓS o header VfsResp no payload; vfs_read já avança o offset.
            let fd = arg0;
            if fd >= MAX_OPEN_FILES {
                VfsResp {
                    result: VfsResult::Denied,
                    arg0: 0,
                    arg1: 0,
                }
            } else {
                let cap = 64 - core::mem::size_of::<VfsResp>();
                let want = arg1.min(cap);
                match vfs_read(fd, &mut data[..want], msg.src) {
                    Ok(n) => {
                        data_len = n;
                        VfsResp {
                            result: VfsResult::Ok,
                            arg0: n,
                            arg1: 0,
                        }
                    }
                    Err(e) => VfsResp {
                        result: VfsResult::Denied,
                        arg0: e as usize,
                        arg1: 0,
                    },
                }
            }
        }
        3 /*Write*/ => {
            // Dados do cliente vêm inline após o header VfsReq do payload.
            let hdr = core::mem::size_of::<VfsReq>();
            let n = arg1.min(msg.payload.len() - hdr);
            match vfs_write(arg0, &msg.payload[hdr..hdr + n], msg.src) {
                Ok(w) => VfsResp {
                    result: VfsResult::Ok,
                    arg0: w,
                    arg1: 0,
                },
                Err(e) => VfsResp {
                    result: VfsResult::Denied,
                    arg0: e as usize,
                    arg1: 0,
                },
            }
        }
        4 /*Stat*/ => {
            // arg1 = índice do arquivo
            match vfs_stat(arg1) {
                Ok(st) => VfsResp {
                    result: VfsResult::Ok,
                    arg0: st.size,
                    arg1: st.is_dir as usize,
                },
                Err(e) => VfsResp {
                    result: VfsResult::NotFound,
                    arg0: e as usize,
                    arg1: 0,
                },
            }
        }
        5 /*Readdir*/ => VfsResp {
            result: VfsResult::NotReady,
            arg0: 0,
            arg1: 0,
        },
        6 /*Close*/ => match vfs_close(arg0, msg.src) {
            Ok(()) => VfsResp {
                result: VfsResult::Ok,
                arg0: 0,
                arg1: 0,
            },
            Err(e) => VfsResp {
                result: VfsResult::Denied,
                arg0: e as usize,
                arg1: 0,
            },
        },
        _ => VfsResp {
            result: VfsResult::Denied,
            arg0: 0,
            arg1: 0,
        },
    };

    let mut resp_msg = IpcMessage {
        src: msg.dst,
        dst: msg.src,
        payload: [0; 64],
        flags: 0,
    };
    unsafe {
        core::ptr::write_unaligned(resp_msg.payload.as_mut_ptr() as *mut VfsResp, resp);
    }
    if data_len > 0 {
        let off = core::mem::size_of::<VfsResp>();
        unsafe {
            core::ptr::copy_nonoverlapping(
                data.as_ptr(),
                resp_msg.payload.as_mut_ptr().add(off),
                data_len,
            );
        }
    }
    Ok(resp_msg)
}

/// Inicializa o servidor VFS (chamado na criação da tarefa do servidor).
pub fn vfs_init() -> KernelResult<()> {
    ramfs_init();
    Ok(())
}

/// Entry point da tarefa servidor VFS. Faz loop recebendo mensagens IPC
/// de qualquer origem (`src = 0`) e despachando para `handle_ipc`.
#[link_section = ".user.text"]
#[no_mangle]
pub extern "C" fn vfs_server_entry() -> ! {
    unsafe { vfs_init().ok() };

    loop {
        // Aguarda mensagem IPC de qualquer origem.
        let mut msg = IpcMessage {
            src: 0,
            dst: 0,
            payload: [0; 64],
            flags: 0,
        };

        let ret = unsafe { syscall(Syscall::IpcRecv, 0, &mut msg as *mut IpcMessage as usize, 0) };

        if ret == 0 {
            if let Ok(resp) = handle_ipc(&msg) {
                // Responde de volta ao remetente original.
                unsafe {
                    syscall(
                        Syscall::IpcSend,
                        msg.src,
                        &resp as *const IpcMessage as usize,
                        0,
                    );
                }
            }
        }

        // Yield para não travar a CPU entre mensagens.
        unsafe { syscall(Syscall::Yield, 0, 0, 0) };
    }
}
