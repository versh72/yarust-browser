#[path = "support/allocations.rs"]
mod allocations;

use yandex_browser_port::{
    pak::Pack,
    snapshot::{
        Primitive::{self, *},
        Snapshot,
    },
    v8_generator::{compile, CompileError},
    v8_ignition::Error,
};

#[test]
fn arithmetic_and_precedence() {
    for (expression, n) in [
        ("a+b*3", 14.0),
        ("(a+b)*3", 18.0),
        ("a-b-b", -6.0),
        ("a**3**2", 512.0),
        ("a+200", 202.0),
        ("a+65536", 65538.0),
        ("a<<b+1", 64.0),
        ("a^b&3", 2.0),
        ("65536>>>a", 16384.0),
        ("(a-b)>>>0", 4294967294.0),
    ] {
        let f = compile(&format!("function(a,b){{return {expression};}}")).unwrap();
        assert_eq!(
            f.call(&[Number(2.0), Number(4.0)]),
            Ok(Number(n)),
            "{expression}"
        );
    }
    let f = compile("function(a,b){return a===b}").unwrap();
    assert_eq!(f.call(&[]), Ok(Boolean(true)));
    assert_eq!(f.call(&[Number(1.0)]), Ok(Boolean(false)));
    let f = compile("function(a){return a+1}").unwrap();
    assert_eq!(f.call(&[Latin1(b"1")]), Err(Error::StringConversion));
    let rhs = "(a+b)+(".repeat(19) + "a" + &")".repeat(19);
    let deep = compile(&format!("function(a,b){{return {rhs}}}")).unwrap();
    assert!(deep.register_count() > 16);
    assert_eq!(deep.call(&[Number(1.0), Number(2.0)]), Ok(Number(58.0)));
}

#[test]
fn unsupported_source_never_silently_truncated() {
    for source in [
        "function(a){return\n a}",
        "function(a){return a} extra",
        "function(a){return a.b}",
        "function(a){return b}",
        "function(a){return a++}",
        "function(a){return a&&}",
        "function(a){return a+++1}",
        "function(a){return -a**2}",
        "function(a){return a?1}",
        "function(class){return class}",
        "functionx(a){return a}",
        "function if(){return 1}",
        "function(a){return a();}",
        "function(a,a){return a}",
        "function(a){return 01}",
        "function(a){return a + }",
        "function(a){return a; return 0}",
        "function(a){return π}",
        "function(a){let a=1;return a}",
        "function(){const x=1;x++;return x}",
        "function(){if(true)let x=2;return x}",
        "function(){for(let i=0;i<5;i++){}return i}",
        "function(a){if(a){let b=a}return b}",
        "function(a){a\n++;return a}",
        "function(a){let b=b;return b}",
        "function(a){let x=a,x=2;return x}",
        "function(a){if(a)return 3 else return 1}",
    ] {
        assert!(compile(source).is_err(), "{source}")
    }
    assert!(matches!(
        compile(&format!("function(){{return {}1}}", "(".repeat(1000))),
        Err(CompileError::Limit)
    ));
}

#[test]
fn nested_loops_and_scoped_registers() {
    let f = compile(
        "function(a){
        let sum=0;
        for(let i=0;i<a;i++){
            let j=i;
            while(j>0){
                const delta=j*2;
                if(delta>12)return -1;
                sum+=delta;
                j--
            }
        }
        const i=sum+1;
        return i
    }",
    )
    .unwrap();
    let mut frame = vec![Null; f.frame_size()];
    assert_eq!(f.register_count(), 4);
    let requests = allocations::count(|| {
        for (n, expected) in [(0, 1), (3, 9), (8, -1), (7, 113), (1, 1)] {
            assert_eq!(
                f.call_with_frame(&[Number(n as f64)], &mut frame),
                Ok(Number(expected as f64))
            );
        }
    });
    assert_eq!(requests, 0);
}

#[test]
fn loop_budget_and_implicit_return() {
    let f = compile("function(a){while(a){}if(a===null)return 1}").unwrap();
    assert_eq!(f.call(&[Boolean(true)]), Err(Error::StepLimit));
    assert_eq!(f.call(&[Null]), Ok(Number(1.0)));
    assert_eq!(f.call(&[]), Ok(Undefined));
    let nested = format!("function(){{{}return 1{}}}", "{".repeat(30), "}".repeat(30));
    assert!(matches!(compile(&nested), Err(CompileError::Limit)));
}

#[test]
#[ignore = "requires resources.pak and v8_context_snapshot.bin from the browser"]
fn mojo_from_browser_resources() {
    let dir = std::path::PathBuf::from(std::env::var_os("YANDEX_COMPAT_DIR").unwrap());
    let pack = Pack::open(dir.join("resources.pak")).unwrap();
    let mut bytes = Vec::new();
    pack.copy_webui_path("mojo/mojo/public/js/bindings.js", &mut bytes)
        .unwrap()
        .unwrap();
    let js = std::str::from_utf8(&bytes).unwrap();
    let binding = |name: &str| {
        let (_, body) = js.split_once(&format!("mojo.internal.{name}=")).unwrap();
        compile(&body[..=body.find('}').unwrap()]).unwrap()
    };
    let align = binding("align");
    assert_eq!(align.parameter_count(), 2);
    assert_eq!(align.register_count(), 1);
    let requests = allocations::count(|| {
        for n in [1u32, 2, 3, 4, 8, 16, 32, 64, 256, 4096] {
            for offset in 0u32..=4096 {
                let value = align
                    .call(&[Number(offset as f64), Number(n as f64)])
                    .unwrap();
                assert_eq!(value, Number((offset.div_ceil(n) * n) as f64));
            }
        }
    });
    assert_eq!(requests, 0);
    let nil = binding("isNullOrUndefined");
    assert_eq!(nil.bytes(), [0x0b, 3, 0x1f, 0xb9]);
    let path = std::env::var_os("YANDEX_V8_SNAPSHOT")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir.join("v8_context_snapshot.bin"));
    let data = std::fs::read(path).unwrap();
    let snapshot = Snapshot::parse(&data).unwrap();
    let heap = snapshot.read_only_heap().unwrap();
    for tag in [
        0x11, 0x2d, 0x55, 0x71, 0x49, 0x41d1, 0xf79, 0xf91, 0xf9d, 0xfa9, 0,
    ] {
        let value: Primitive = heap.primitive(tag).unwrap();
        assert_eq!(nil.call(&[value]), Ok(Boolean(matches!(tag, 0x11 | 0x2d))));
    }
    assert_eq!(nil.call(&[]), Ok(Boolean(true)));
}

#[test]
fn large_frame_can_be_reused_without_allocating() {
    let f = compile("function(a,b,c,d,e,f,g,h){return a+h}").unwrap();
    assert!(f.frame_size() > 8);
    let args = [Number(2.0); 8];
    let mut frame = vec![Null; f.frame_size()];
    let direct = allocations::count(|| {
        assert_eq!(f.call(&args), Ok(Number(4.0)));
    });
    assert!(direct > 0, "control call did not register a heap request");
    let reused = allocations::count(|| {
        for _ in 0..1000 {
            assert_eq!(f.call_with_frame(&args, &mut frame), Ok(Number(4.0)));
        }
    });
    assert_eq!(reused, 0);
}

#[test]
fn reuse_and_short_circuit() {
    let f =
        compile("function select(enabled,value,other){return enabled ? value : other}").unwrap();
    let mut slots = [Null; 5];
    assert_eq!(
        f.call_with_frame(&[], &mut slots[..3]),
        Err(Error::FrameTooSmall)
    );
    assert_eq!(
        f.call_with_frame(&[Boolean(true), Number(2.0), Number(9.0)], &mut slots),
        Ok(Number(2.0))
    );
    assert_eq!(f.call_with_frame(&[], &mut slots), Ok(Undefined));
    assert_eq!(slots, [Undefined, Undefined, Undefined, Undefined, Null]);
    let f = compile("function(a,b){return a || b && a+1}").unwrap();
    assert_eq!(f.call(&[Latin1(b"ok"), Boolean(true)]), Ok(Latin1(b"ok")));
    assert_eq!(f.call(&[Latin1(b""), Null]), Ok(Null));
    assert_eq!(
        f.call(&[Latin1(b""), Boolean(true)]),
        Err(Error::StringConversion)
    );
    let f = compile("function(a){return a!==void 0 ? (-a)**2 : 1}").unwrap();
    assert_eq!(f.call(&[]), Ok(Number(1.0)));
    assert_eq!(f.call(&[Number(3.0)]), Ok(Number(9.0)));
}

#[test]
#[ignore = "uses resources.pak of 26.11.2.1267 or 26.11.3.960"]
fn packed_expressions() {
    let dir = std::path::PathBuf::from(std::env::var_os("YANDEX_COMPAT_DIR").unwrap());
    let (expressions, letters) = match dir.file_name().unwrap().to_str().unwrap() {
        "26.11.2.1267" => (56507, 56577),
        "26.11.3.960" => (56537, 56610),
        other => panic!("unsupported resources.pak version {other}"),
    };
    let pack = Pack::open(dir.join("resources.pak")).unwrap();
    let mut bytes = Vec::new();
    let mut id = None;
    let mut extract = |resource: u16, prefix: &str| {
        if id != Some(resource) {
            bytes.clear();
            pack.copy_decoded(resource, &mut bytes).unwrap().unwrap();
            id = Some(resource);
        }
        let js = std::str::from_utf8(&bytes).unwrap();
        let start = js
            .find(prefix)
            .unwrap_or_else(|| panic!("{resource}: {prefix}"));
        let src = &js[start..];
        compile(&src[..=src.find('}').unwrap()]).unwrap()
    };
    let decode = extract(34091, "function b64ToUint6(nChr){");
    for (index, c) in b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
        .iter()
        .enumerate()
    {
        assert_eq!(decode.call(&[Number(*c as f64)]), Ok(Number(index as f64)));
    }
    let lerp = extract(34091, "function lerp(percentage,lo,hi){");
    assert_eq!(
        lerp.call(&[Number(0.25), Number(-2.0), Number(6.0)]),
        Ok(Number(0.0))
    );
    let hue = extract(34091, "function hue2rgb(p,q,t){");
    for (t, v) in [
        (-0.75, 1.0),
        (0.25, 1.0),
        (1.25, 1.0),
        (0.0, 0.0),
        (0.75, 0.0),
        (0.125, 0.75),
    ] {
        assert_eq!(
            hue.call(&[Number(0.0), Number(1.0), Number(t)]),
            Ok(Number(v))
        );
    }
    let ratio = extract(34091, "function(numerator,denominator){if(denominator===0)");
    let percentage = extract(34091, "function computePercentage(valueA,valueB){");
    assert_eq!(ratio.call(&[Number(3.0), Number(0.0)]), Ok(Number(0.0)));
    assert_eq!(ratio.call(&[Number(3.0), Number(4.0)]), Ok(Number(0.75)));
    assert_eq!(
        percentage.call(&[Number(0.0), Number(0.0)]),
        Ok(Number(0.0))
    );
    assert_eq!(
        percentage.call(&[Number(3.0), Number(4.0)]),
        Ok(Number(75.0))
    );
    let distance = extract(39951, "function Nu(t,n,e,r){const i=t-e");
    assert_eq!(
        distance.call(&[1., 2., 4., 6.].map(Number)),
        Ok(Number(25.0))
    );
    let circle = extract(39951, "function ku(t,n,e,r,i,o,a,u){const c=t-a");
    for (x, expected) in [(1., false), (3., true)] {
        assert_eq!(
            circle.call(&[0., 0., 2., 0., 0., 2., x, x].map(Number)),
            Ok(Boolean(expected))
        );
    }
    let linear = extract(41001, "function Mt(e,t,r,o,n){let a=(o-t)");
    assert_eq!(
        linear.call(&[1., 2., 5., 10., 3.].map(Number)),
        Ok(Number(6.0))
    );
    let upper = extract(41127, "function ca(t){let e=9;for(");
    for (n, want) in [(9., 9.), (10., 99.), (99., 99.), (1000., 9999.)] {
        assert_eq!(upper.call(&[Number(n)]), Ok(Number(want)));
    }
    let present = extract(expressions, "function Pi(dt){if(dt!==null)");
    assert_eq!(present.call(&[Null]), Ok(Undefined));
    assert_eq!(present.call(&[Boolean(false)]), Ok(Boolean(false)));
    let letter = extract(letters, "function ur(e){const t=e|32;");
    for c in 0u8..=127 {
        assert_eq!(
            letter.call(&[Number(c as f64)]),
            Ok(Boolean(c.is_ascii_alphabetic()))
        );
    }
    let digit = extract(293, "function f(o,e){return o+22");
    for i in 0..36 {
        for flag in [0, 1] {
            let expected = if i < 26 {
                i + 97 - flag * 32
            } else {
                i + 22 - flag * 32
            };
            assert_eq!(
                digit.call(&[Number(i as f64), Number(flag as f64)]),
                Ok(Number(expected as f64))
            );
        }
    }
    let interpolate = extract(
        758,
        if dir.ends_with("26.11.2.1267") {
            "function or(t,e,i){return t*(1-i)"
        } else {
            "function pr(t,e,i){return t*(1-i)"
        },
    );
    let fraction = extract(758, "function(t){return t>0&&t<1}");
    let normalize = if dir.ends_with("26.11.2.1267") {
        let equal = extract(759, "function pa(e,t){return e===t}");
        for (x, y, want) in [
            (Null, Undefined, false),
            (Null, Null, true),
            (Number(-0.), Number(0.), true),
            (Number(f64::NAN), Number(f64::NAN), false),
        ] {
            assert_eq!(equal.call(&[x, y]), Ok(Boolean(want)));
        }
        // The newer pack adds the normalization helper. Keep its regression cases on both builds.
        compile("function normalize(e,t,n){return t===n?0:(e-t)/(n-t)}").unwrap()
    } else {
        extract(759, "function xp(e,t,n){return t===n?")
    };
    let cmp = extract(18631, "function i(e,t){return e<t?");
    let uint = extract(34091, "function toUInt32(x){return x>>>0;");
    let same = extract(expressions, "function __r(t,r){return t===r||");
    let default = extract(expressions, "function(S,R,L){return R!==void 0?");
    let median = extract(expressions, "function(r,a,o){return a<=r&&r<=o||");
    assert_eq!(
        default.call(&[Number(1.0), Undefined, Number(2.0)]),
        Ok(Number(2.0))
    );
    assert_eq!(
        default.call(&[Null, Boolean(false), Number(2.0)]),
        Ok(Boolean(false))
    );
    assert_eq!(
        same.call(&[Number(f64::NAN), Number(f64::NAN)]),
        Ok(Boolean(true))
    );
    for i in -16i32..=16 {
        let a = Number(i as f64);
        assert_eq!(uint.call(&[a]), Ok(Number(i as u32 as f64)));
        let x = Number(i as f64 / 8.0);
        assert_eq!(fraction.call(&[x]), Ok(Boolean(i > 0 && i < 8)));
        assert_eq!(
            interpolate.call(&[Number(3.0), Number(11.0), x]),
            Ok(Number((i + 3) as f64))
        );
        assert_eq!(
            normalize.call(&[a, Number(1.0), Number(1.0)]),
            Ok(Number(0.0))
        );
        assert_eq!(
            normalize.call(&[a, Number(1.0), Number(9.0)]),
            Ok(Number((i - 1) as f64 / 8.0))
        );
        for j in -8..=8 {
            let b = Number(j as f64);
            assert_eq!(cmp.call(&[a, b]), Ok(Number((i - j).signum() as f64)));
            assert_eq!(same.call(&[a, b]), Ok(Boolean(i == j)));
            for k in -4..=4 {
                let mut values = [i, j, k];
                values.sort_unstable();
                assert_eq!(
                    median.call(&[a, b, Number(k as f64)]),
                    Ok(Number(values[1] as f64))
                );
            }
        }
    }
}
