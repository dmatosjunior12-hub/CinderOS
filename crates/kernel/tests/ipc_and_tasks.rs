//! Testes de host do kernel (estado global: um teste por arquivo, rodar com --test-threads=1).
//! Rodar: scripts/check.sh

use kernel::*;

fn msg(b0: u8) -> IpcMessage {
    let mut payload = [0u8; 64];
    payload[0] = b0;
    IpcMessage {
        src: 0xBAD,
        dst: 0,
        payload,
        flags: 0,
    }
}

#[test]
fn tasks_ipc_and_limits() {
    let a = add_task(1, 0, 0x100).unwrap();
    let b = add_task(1, 0, 0x200).unwrap();

    // sp e mepc persistem (regressao: escritas em copia de Option<Task>)
    unsafe {
        set_current_pid(a);
        save_current_sp(0xdead);
        save_current_mepc(0x1234);
    }
    assert_eq!(task_sp(a), 0xdead);
    assert_eq!(task_mepc(a), 0x1234);
    assert_eq!(task_mepc(b), 0x200, "mepc inicial deve ser o entry");
    assert_eq!(task_sp(b) % 16, 0, "pilha alinhada a 16 B");

    // IPC: entrega, payload e src carimbado pelo kernel
    unsafe {
        ipc_send(b, &msg(7)).unwrap();
        set_current_pid(b);
    }
    let mut out = msg(0);
    unsafe { ipc_recv(0, &mut out).unwrap() };
    assert_eq!(out.payload[0], 7);
    assert_eq!(
        out.src, a,
        "src deve ser o PID do remetente, nao o do payload"
    );

    // fila vazia: NotReady
    assert_eq!(unsafe { ipc_recv(0, &mut out) }, Err(KernelError::NotReady));

    // fila cheia e destino invalido
    unsafe {
        set_current_pid(a);
        for _ in 0..IPC_Q {
            ipc_send(b, &msg(1)).unwrap();
        }
        assert_eq!(ipc_send(b, &msg(1)), Err(KernelError::NoMem));
        assert_eq!(ipc_send(99, &msg(1)), Err(KernelError::InvalidTask));
    }

    // capacidade: exatamente MAX_TASKS
    let mut n = 2;
    while add_task(1, 0, 0x300).is_ok() {
        n += 1;
    }
    assert_eq!(n, MAX_TASKS);

    // Spawn cheio retorna 0 (nao colide com PID valido)
    assert_eq!(syscall_handler(Syscall::Spawn, 0, 1, 0x300), 0);
}
