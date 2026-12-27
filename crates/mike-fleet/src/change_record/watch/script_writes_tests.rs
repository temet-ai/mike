use super::*;

fn target(script: &str) -> Option<String> {
    only_target(script)
}

#[test]
fn a_script_with_one_write_names_the_file_it_writes() {
    let written = Some("/w/src/a.rs".to_owned());
    assert_eq!(target("open('/w/src/a.rs', 'w').write(text)"), written);
    assert_eq!(
        target("p = '/w/src/a.rs'\ns = open(p).read()\nopen(p, 'w').write(s)"),
        written
    );
    assert_eq!(
        target("from pathlib import Path\np = Path('/w/src/a.rs')\np.write_text(p.read_text())"),
        written
    );
    assert_eq!(
        target("const p = '/w/src/a.rs';\nfs.writeFileSync(p, text)"),
        written
    );
}

#[test]
fn the_file_a_script_only_reads_is_not_the_one_it_writes() {
    let script = "s = open('/w/src/a/mod.rs').read()\nopen('/w/src/b/mod.rs', 'w').write(s)";
    assert_eq!(target(script), Some("/w/src/b/mod.rs".to_owned()));
}

#[test]
fn a_script_whose_targets_differ_or_cannot_be_read_names_no_file() {
    for script in [
        "open('/w/a.rs','w').write(x)\nopen('/w/b.rs','w').write(y)",
        "for p in ['/w/a.rs', '/w/b.rs']:\n    open(p, 'w').write(x)",
        "p = '/w/a.rs'\nopen(p,'w').write(x)\np = '/w/b.rs'\nopen(p,'w').write(x)",
        "(root / 'a.rs').write_text(x)",
        "p = '/w/a.rs'\nopen(p,'w').write(x)\n(root / 'b.rs').write_text(x)",
        "import os\nos.chdir('/tmp')\nopen('a.rs','w').write(x)",
        "print(open('/w/a.rs').read())",
    ] {
        assert_eq!(target(script), None, "{script}");
    }
}
