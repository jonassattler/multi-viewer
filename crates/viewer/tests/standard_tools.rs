//! Whether the Standard Tools reckon right: `standard_tools.py` says it, on series whose answer is
//! known. It is run by the Python that the scripts are run by, and skipped where that has no numpy.

use std::path::Path;
use std::process::Command;

use multi_viewer::post;

#[test]
fn the_standard_tools_reckon_right() {
    let named = std::env::var("MULTI_VIEWER_PYTHON").ok().filter(|p| !p.is_empty());
    let python = named.clone().unwrap_or_else(|| post::default_python().to_owned());
    let numpy = Command::new(&python).args(["-c", "import numpy"]).output();
    if !numpy.is_ok_and(|o| o.status.success()) {
        assert!(named.is_none(), "MULTI_VIEWER_PYTHON names {python}, which has no numpy");
        eprintln!("skipped: {python} is not there or has no numpy");
        return;
    }
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/standard_tools.py");
    // Nothing is left in the folder of the scripts, which is what the viewer comes with.
    let ran = Command::new(python).arg("-B").arg(tests).output().unwrap();
    let said = [ran.stdout, ran.stderr].map(|out| String::from_utf8_lossy(&out).into_owned());
    assert!(ran.status.success(), "{}\n{}", said[0], said[1]);
    assert!(said[0].matches("ok  ").count() > 20, "{}", said[0]);
}
