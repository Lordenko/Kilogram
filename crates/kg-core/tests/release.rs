//! Послаблення розробника (фіча `dev`) не мусять потрапити в збірку без неї: ні напряму, ні через
//! чужу залежність, яка ввімкнула б фічу всьому workspace.

#[test]
fn developer_switches_are_only_in_developer_builds() {
    // Збірка з фічею кладе свій бінарник у те саме місце: спершу запусти цей тест, потім збирай її.
    let binary = std::fs::read(env!("CARGO_BIN_EXE_kilogram")).unwrap();
    let marker = b"KG_DEV_";
    let found = binary.windows(marker.len()).any(|w| w == marker);
    assert_eq!(found, cfg!(feature = "dev"));
}
