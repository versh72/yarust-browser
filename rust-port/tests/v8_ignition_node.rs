//! Node is an independent test oracle. No Node dependency in the library.
//! Only use unprefixed instructions with the same length and operand layout.
//! The selected functions use neither constant pools nor handler tables.
use std::process::Command;
use yandex_browser_port::{
    snapshot::Primitive::{self, *},
    v8_ignition::{Bytecode, OPCODES},
};

fn encode(value: Primitive<'_>) -> String {
    match value {
        Number(n) if n.is_nan() => "NaN".into(),
        Number(n) => format!("{:016x}", n.to_bits()),
        Boolean(b) => b.to_string(),
        Undefined => "undefined".into(),
        Null => "null".into(),
        Latin1(s) => String::from_utf8(s.to_vec()).unwrap(),
    }
}

fn check(body: &str, inputs: &[(f64, f64)]) {
    // Decimal formatting preserves -0 and spells infinities as JS literals.
    let literal = |v: f64| match v {
        f64::INFINITY => "Infinity".to_owned(),
        f64::NEG_INFINITY => "-Infinity".to_owned(),
        _ => v.to_string(),
    };
    let pairs = inputs
        .iter()
        .map(|&(a, b)| format!("[{},{}]", literal(a), literal(b)))
        .collect::<Vec<_>>()
        .join(",");
    let script = format!(
        r#"
        function yb_check(a,b){{ {body} }}
        const buf=Buffer.alloc(8);
        for (const [a,b] of [{pairs}]) {{
            let value=yb_check(a,b);
            if(typeof value==='number'&&!Number.isNaN(value)){{
                buf.writeDoubleBE(value);
                value=buf.toString('hex');
            }}
            console.log('RESULT '+value);
        }}
    "#
    );
    let output = Command::new("node")
        .args([
            "--print-bytecode",
            "--print-bytecode-filter=yb_check",
            "-e",
            &script,
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    let mut bytes = Vec::new();
    let mut registers = None;
    let mut expected = Vec::new();
    let mut length = None;
    for line in text.lines() {
        if let Some(result) = line.strip_prefix("RESULT ") {
            expected.push(result)
        }
        if let Some(n) = line.strip_prefix("Register count ") {
            registers = Some(n.parse::<usize>().unwrap())
        }
        if let Some(n) = line.strip_prefix("Bytecode length: ") {
            length = Some(n.parse::<usize>().unwrap())
        }
        let Some((location, fields)) = line.split_once(" : ") else {
            continue;
        };
        let Some((_, pc)) = location.split_once(" @ ") else {
            continue;
        };
        assert_eq!(pc.trim().parse::<usize>().unwrap(), bytes.len());
        let mut tokens = fields.split_ascii_whitespace().peekable();
        let mut raw = Vec::new();
        while tokens
            .peek()
            .is_some_and(|s| s.len() == 2 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            raw.push(u8::from_str_radix(tokens.next().unwrap(), 16).unwrap());
        }
        let name = tokens.next().unwrap();
        let id = OPCODES
            .iter()
            .position(|op| op.0 == name)
            .unwrap_or_else(|| panic!("{line}"));
        assert_eq!(OPCODES[id].1[0] as usize, raw.len(), "{line}");
        raw[0] = id as u8;
        bytes.extend(raw);
    }
    assert_eq!(length, Some(bytes.len()));
    assert_eq!(expected.len(), inputs.len());
    let code = Bytecode::new(&bytes).unwrap();
    let f =
        yandex_browser_port::v8_generator::compile(&format!("function yb_check(a,b){{ {body} }}"))
            .unwrap();
    let mut locals = vec![Undefined; registers.unwrap()];
    for (&(a, b), result) in inputs.iter().zip(expected) {
        let mut args = [Undefined, Number(a), Number(b)];
        let actual = code
            .run(&[], &mut args, &mut locals, 10000)
            .unwrap_or_else(|e| panic!("{e:?} {body} {bytes:x?}"));
        assert_eq!(encode(actual), result, "{body} ({a},{b})");
        assert_eq!(
            encode(f.call(&[Number(a), Number(b)]).unwrap()),
            result,
            "generated {body} ({a},{b})"
        );
    }
}

#[test]
#[ignore = "requires Node.js with --print-bytecode"]
fn compare_v8_handlers() {
    let numbers = [
        f64::NEG_INFINITY,
        -4294967297.5,
        -32.0,
        -1.0,
        -0.0,
        0.0,
        1.0,
        2.0,
        3.5,
        31.0,
        32.0,
        4294967295.0,
        f64::INFINITY,
        f64::NAN,
    ];
    let inputs: Vec<_> = numbers
        .iter()
        .flat_map(|&a| numbers.iter().map(move |&b| (a, b)))
        .collect();
    for body in [
        "return a+(b-a%b)%b",
        "return a/b",
        "return a*b",
        "return (a<<b) ^ (b>>a) | (a>>>b)",
        "return (~a & b) >>> 0",
        "return a===b",
        "return a<=b",
        "return a ? -b : !b",
        "return a>0 ? a+3 : b-7",
        "return typeof a",
    ] {
        check(body, &inputs);
    }
    let powers: Vec<_> = numbers
        .iter()
        .flat_map(|&a| {
            [
                -f64::INFINITY,
                -2.0,
                -1.0,
                0.0,
                1.0,
                2.0,
                f64::INFINITY,
                f64::NAN,
            ]
            .map(|b| (a, b))
        })
        .collect();
    check("return a**b", &powers);
    let loops: Vec<_> = (0..=50)
        .flat_map(|n| [-5.0, 0.0, 1.25, 8.0].map(|b| (n as f64, b)))
        .collect();
    check(
        "let sum=0; for(let i=0;i<a;i++){sum+=b*i}return sum",
        &loops,
    );
    check(
        "let sum=0;while(a>0){if(a>5){sum+=b}else{sum-=b}a--}return sum",
        &loops,
    );
}
