use std::process::Command;
use yandex_browser_port::icu::IcuPackage;
use yandex_browser_port::v8_date::{date_utc, icu_dates, DateCache, Fields};

fn fields(f: Fields) -> [i32; 8] {
    [
        f.year,
        f.month.into(),
        f.day.into(),
        f.weekday.into(),
        f.hour.into(),
        f.minute.into(),
        f.second.into(),
        f.millisecond.into(),
    ]
}

#[test]
#[ignore = "uses node and browsericu.dat"]
fn local_dates_against_javascript() {
    let dir = std::env::var_os("YANDEX_COMPAT_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            r"C:\Program Files\Yandex\YandexBrowser\Application\26.11.2.1267".into()
        });
    let bytes = std::fs::read(dir.join("browsericu.dat")).unwrap();
    let data = IcuPackage::parse(&bytes)
        .unwrap()
        .entry("icudt78l/zoneinfo64.res")
        .unwrap();
    assert!(
        matches!(icu_dates(data,"Unknown/City"),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    );
    for (zone, transitions) in [
        ("America/New_York", [1710054000000_i64, 1730613600000]),
        ("Australia/Lord_Howe", [1712415600000, 1728142200000]),
        ("Europe/Moscow", [1301180400000, 1414274400000]),
        ("US/Eastern", [-21488400000, -5767200000]),
    ] {
        let output = Command::new("node")
            .env("TZ", zone)
            .args([
                "-e",
                r#"
process.env.TZ = process.env.TZ;
for (const transition of process.argv.slice(1).map(Number)) {
  function check(t) {
    const d = new Date(t);
    console.log([t,d.getFullYear(),d.getMonth(),d.getDate(),d.getDay(),
      d.getHours(),d.getMinutes(),d.getSeconds(),d.getMilliseconds()].join(' '));
  }
  for (let i=-900; i<=900; ++i) check(transition+i*60000);
  for (const i of [1,-1,0]) check(transition+i);
}
"#,
            ])
            .arg("--")
            .args(transitions.map(|v| v.to_string()))
            .output()
            .expect("node.exe");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let mut dates = icu_dates(data, zone).unwrap();
        let mut count = 0;
        for line in std::str::from_utf8(&output.stdout).unwrap().lines() {
            let mut words = line.split_ascii_whitespace();
            let value = words.next().unwrap().parse::<f64>().unwrap();
            let expected = words.map(|s| s.parse::<i32>().unwrap()).collect::<Vec<_>>();
            assert_eq!(
                fields(dates.try_local(value).unwrap().unwrap()).as_slice(),
                expected,
                "{zone} {line}"
            );
            count += 1;
        }
        assert_eq!(count, 3608);
    }
}

#[test]
#[ignore = "uses node as an independent JavaScript reference"]
fn numeric_dates_against_javascript() {
    let output = Command::new("node")
        .args([
            "-e",
            r#"
function fields(t) {
  const d = new Date(t);
  console.log(['d',t,d.toISOString(),d.getUTCFullYear(),d.getUTCMonth(),d.getUTCDate(),
    d.getUTCDay(),d.getUTCHours(),d.getUTCMinutes(),d.getUTCSeconds(),
    d.getUTCMilliseconds()].join(' '));
}
function utc(...args) {
  console.log(['u',Date.UTC(...args),...args].join(' '));
}
for (const t of [-8640000000000000,8640000000000000,-1.7,-0.5,0.5]) fields(t);
for (let i=-5000; i<=5000; ++i) {
  fields(i*1727999901237);
  utc(i*53.5, i%36-15.5, i%40, i%25, i%90, i%72, i%1800);
}
utc(); utc(-0.5); utc(99.99); utc(100); utc(NaN); utc(0,NaN); utc(Infinity);
utc(-271821,3,20); utc(275760,8,13); utc(275760,8,13,0,0,0,1);
utc(800000,-9600000); utc(1970,0,1,0,0,0,0,NaN);
"#,
        ])
        .output()
        .expect("node.exe");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut cache = DateCache::default();
    let mut counts = [0usize; 2];
    for line in std::str::from_utf8(&output.stdout).unwrap().lines() {
        let mut words = line.split_ascii_whitespace();
        let kind = words.next().unwrap();
        let value = words.next().unwrap().parse::<f64>().unwrap();
        match kind {
            "d" => {
                assert_eq!(
                    cache.to_iso_string(value).unwrap().to_string(),
                    words.next().unwrap(),
                    "{line}"
                );
                let f = cache.utc(value).unwrap();
                let fields = fields(f);
                let expected = words.map(|s| s.parse::<i32>().unwrap()).collect::<Vec<_>>();
                assert_eq!(fields.as_slice(), expected, "{line}");
                counts[0] += 1;
            }
            "u" => {
                let args = words.map(|s| s.parse::<f64>().unwrap()).collect::<Vec<_>>();
                let actual = date_utc(&args);
                assert!(
                    actual == value || (actual.is_nan() && value.is_nan()),
                    "{line}: got {actual}"
                );
                counts[1] += 1;
            }
            _ => panic!("{line}"),
        }
    }
    assert_eq!(counts, [10006, 10013]);
}
