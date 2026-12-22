use super::*;

fn process(pid: u32, parent: Option<u32>, webview: bool) -> ProcessSample {
    ProcessSample {
        pid: Pid::from_u32(pid),
        parent: parent.map(Pid::from_u32),
        started: 1,
        webview,
        memory: 0,
        usage: Usage::default(),
    }
}

#[test]
fn separates_webviews_and_workloads_without_collecting_unrelated_processes() {
    // Reverse order exercises descendants found before their parents.
    let processes = [
        process(6, Some(5), true),
        process(5, Some(1), false),
        process(4, Some(3), false),
        process(3, Some(1), true),
        process(2, None, true),
        process(1, None, false),
    ];
    let roles = roles(&processes, Pid::from_u32(1));
    assert_eq!(roles.get(&Pid::from_u32(1)), Some(&Role::Native));
    assert_eq!(roles.get(&Pid::from_u32(3)), Some(&Role::Webview));
    assert_eq!(roles.get(&Pid::from_u32(4)), Some(&Role::Webview));
    assert_eq!(roles.get(&Pid::from_u32(5)), Some(&Role::Workload));
    assert_eq!(roles.get(&Pid::from_u32(6)), Some(&Role::Workload));
    assert!(!roles.contains_key(&Pid::from_u32(2)));
}
