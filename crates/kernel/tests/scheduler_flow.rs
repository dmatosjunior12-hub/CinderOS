//! Fluxo real do escalonador: tick() + schedule_next(), como o trap_handler faz.

use kernel::*;

fn step() -> usize {
    tick();
    let n = schedule_next();
    unsafe { set_current_pid(n) };
    n
}

#[test]
fn round_robin_and_priority() {
    let a = add_task(1, 0, 0x100).unwrap();
    let b = add_task(1, 0, 0x200).unwrap();
    unsafe { set_current_pid(a) };

    // mesma prioridade: alterna estritamente (regressao: Running nunca voltava a Ready)
    let seq: Vec<usize> = (0..8).map(|_| step()).collect();
    assert_eq!(seq, vec![b, a, b, a, b, a, b, a]);

    // ticks contados para ambas
    let mut ticks = Vec::new();
    for_each_task(|t| ticks.push(t.ticks));
    assert!(ticks.iter().all(|&t| t > 0), "ticks: {:?}", ticks);

    // prioridade maior vence sempre enquanto Ready
    let hi = add_task(5, 0, 0x300).unwrap();
    let seq: Vec<usize> = (0..4).map(|_| step()).collect();
    assert!(seq.iter().all(|&p| p == hi), "seq: {:?}", seq);
}
