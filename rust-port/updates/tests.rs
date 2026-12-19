use super::*;
use serde_json::json;
use std::fs;

fn image() -> Vec<u8> {
    let mut data = vec![0; 512];
    data[..2].copy_from_slice(b"MZ");
    data[60] = 128;
    data[128..134].copy_from_slice(b"PE\0\0\x64\x86");
    data[150] = 2;
    data[152..154].copy_from_slice(b"\x0b\x02");
    data
}
fn release() -> Value {
    let digest = format!("sha256:{:x}", Sha256::digest(image()));
    json!({"tag_name":"v1.10.0","draft":false,"prerelease":false,"assets":[{
 "name":NAME,"state":"uploaded","browser_download_url":format!("{DOWNLOAD}/v1.10.0/{NAME}"),"size":512,"digest":digest}]})
}
fn offer(r: Value) -> Result<Offer> {
    parse("1.9.9", r.to_string().as_bytes())?.ok_or("missing offer".into())
}
#[test]
fn version_order_and_channels() {
    let body = release().to_string();
    assert_eq!(offer(release()).unwrap().version(), "1.10.0");
    for current in ["1.10.0", "2.0.0"] {
        assert!(parse(current, body.as_bytes()).unwrap().is_none())
    }
    for invalid in ["01.1.1", "1.1", "1.1.1.1", "1.1.2-rc", "1.1.+2"] {
        assert!(numeric(invalid).is_err())
    }
    for field in ["draft", "prerelease"] {
        let mut r = release();
        r[field] = json!(true);
        assert!(parse("1.9.9", r.to_string().as_bytes()).unwrap().is_none())
    }
}
#[test]
fn rejects_unexpected_assets() {
    for (k, v) in [
        ("browser_download_url", json!("https://example.org/a.exe")),
        ("digest", Value::Null),
        ("name", json!("browser.exe")),
        ("size", json!(LIMIT + 1)),
        ("state", json!("open")),
    ] {
        let mut r = release();
        r["assets"][0][k] = v;
        assert!(offer(r).is_err());
    }
    let mut r = release();
    let duplicate = r["assets"][0].clone();
    r["assets"].as_array_mut().unwrap().push(duplicate);
    assert!(offer(r).is_err());
}
#[test]
fn rejects_corrupt_short_long_and_non_app_files() {
    let tmp = tempfile::tempdir().unwrap();
    let mut data = image();
    data[500] = 4;
    let mut o = offer(release()).unwrap();
    for payload in [&data[..], &data[..511], &[0; 513]] {
        assert!(o.stage(tmp.path(), payload).is_err());
    }
    data[151] = 0x20;
    o.digest = format!("{:x}", Sha256::digest(&data));
    assert!(o.stage(tmp.path(), data.as_slice()).is_err());
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0)
}
#[test]
fn installs_and_keeps_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join(NAME);
    fs::write(&exe, b"old").unwrap();
    let staged = offer(release())
        .unwrap()
        .stage(tmp.path(), image().as_slice())
        .unwrap();
    replace(&exe, staged).unwrap();
    assert_eq!(fs::read(&exe).unwrap(), image());
    assert_eq!(
        fs::read(exe.with_extension("exe.previous")).unwrap(),
        b"old"
    )
}
#[test]
fn restores_previous_file_on_failed_move() {
    let tmp = tempfile::tempdir().unwrap();
    let exe = tmp.path().join(NAME);
    fs::write(&exe, b"old").unwrap();
    let staged = offer(release())
        .unwrap()
        .stage(tmp.path(), image().as_slice())
        .unwrap();
    fs::rename(staged.path(), tmp.path().join("moved")).unwrap();
    assert!(replace(&exe, staged).is_err());
    assert_eq!(fs::read(&exe).unwrap(), b"old")
}
