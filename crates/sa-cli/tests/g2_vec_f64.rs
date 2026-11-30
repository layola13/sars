use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/g2_vec_f64/g2_vec_f64.sa")
}

#[test]
fn g2_vec_f64_push_readback_corpus() {
    let path = corpus();
    assert!(path.exists(), "missing corpus {}", path.display());
    let out = Command::new(env!("CARGO_BIN_EXE_sars"))
        .arg("check")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "check rc={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let out = Command::new(env!("CARGO_BIN_EXE_sars"))
        .arg("run")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "run rc={} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stderr.is_empty(),
        "unexpected trap output: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}
