use chronos_office::{OfficeError, OfficeKind, profile_ooxml};
use std::{fs, path::PathBuf};
use tokio_util::sync::CancellationToken;

#[test]
#[ignore = "requires generated fixtures; run scripts/test_office_generator_compat.py"]
fn independently_generated_office_packages() {
    let fixtures = PathBuf::from(
        std::env::var_os("CHRONOS_OFFICE_COMPAT_FIXTURES").expect("fixture directory"),
    );
    let expected = fs::read_to_string(fixtures.join("expected.tsv")).unwrap();
    let mut observed = Vec::new();
    for row in expected.lines() {
        let fields: Vec<_> = row.split('\t').collect();
        let [kind, name, bytes, entries, expanded] = fields.as_slice() else {
            panic!("invalid expectations");
        };
        let kind = match *kind {
            "docx" => OfficeKind::Docx,
            "xlsx" => OfficeKind::Xlsx,
            "pptx" => OfficeKind::Pptx,
            _ => panic!("unexpected generated kind"),
        };
        let path = fixtures.join(name);
        let cancelled = CancellationToken::new();
        cancelled.cancel();
        assert!(matches!(
            profile_ooxml(fs::File::open(&path).unwrap(), &cancelled),
            Err(OfficeError::Cancelled)
        ));
        let before = fs::read(&path).unwrap();
        let actual = profile_ooxml(fs::File::open(&path).unwrap(), &CancellationToken::new())
            .expect("conventional generated package");
        assert_eq!(actual.kind, kind);
        assert_eq!(actual.input_bytes, bytes.parse::<u64>().unwrap());
        assert_eq!(actual.entries, entries.parse::<u64>().unwrap());
        assert_eq!(actual.uncompressed_bytes, expanded.parse::<u64>().unwrap());
        assert_eq!(fs::read(&path).unwrap(), before);
        println!("{kind:?}: {actual:?}");
        observed.push(kind);
    }
    assert_eq!(
        observed,
        [OfficeKind::Docx, OfficeKind::Xlsx, OfficeKind::Pptx]
    );
}
