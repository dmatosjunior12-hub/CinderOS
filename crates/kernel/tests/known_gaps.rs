//! Comportamentos esperados que o kernel ainda NAO cumpre. `cargo test -- --ignored` para ver.

use kernel::*;

#[test]
#[ignore = "Sleep ainda e no-op: vTaskDelay nao atrasa"]
fn sleep_should_block_task() {
    let a = add_task(1, 0, 0x100).unwrap();
    unsafe { set_current_pid(a) };
    syscall_handler(Syscall::Sleep, 5, 0, 0);
    let mut st = None;
    for_each_task(|t| if t.pid == a { st = Some(t.state) });
    assert_ne!(st, Some(TaskState::Ready), "tarefa em Sleep nao pode ficar Ready");
}

#[test]
#[ignore = "Spawn aceita entry = 0 sem validar"]
fn spawn_should_reject_null_entry() {
    assert_eq!(syscall_handler(Syscall::Spawn, 0, 1, 0), 0);
}
