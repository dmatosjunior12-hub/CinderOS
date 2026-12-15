use kernel::*;

#[test]
fn idle_protegida_e_recv_alheio_negado() {
    unsafe { set_current_pid(0) };
    let init = add_task(1, 0, 0x1000).unwrap();
    let idle = add_task(0, 0, 0x1000).unwrap();
    unsafe {
        set_idle(idle);
        set_current_pid(init)
    };

    // A idle nunca pode ser deletada (garante escalonamento).
    assert!(unsafe { delete_task(idle) }.is_err());

    // A tarefa init não pode ler a caixa da idle (não é filha nem src==0).
    let mut msg = IpcMessage {
        src: 0,
        dst: 0,
        payload: [0; 64],
        flags: 0,
    };
    let r = syscall_handler(Syscall::IpcRecv, idle, &mut msg as *mut _ as usize, 0);
    assert_eq!(r, KernelError::Denied as usize);
}

#[test]
fn set_bss_aparece_nas_regioes() {
    let pid = add_task(1, 0, 0x1000).unwrap();
    let custom = Region { base: 0x2000, top: 0x3000, r: true, w: true, x: false };
    unsafe { set_bss(pid, custom) };
    assert_eq!(task_regions(pid)[2], custom);
}
