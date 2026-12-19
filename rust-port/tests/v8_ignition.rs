use yandex_browser_port::{
    snapshot::Primitive::{self, *},
    v8_ignition::{decode, Bytecode, Error, OPCODES},
};

fn eval<'a>(bytes: &[u8], constants: &[Primitive<'a>]) -> Result<Primitive<'a>, Error> {
    Bytecode::new(bytes)?.run(constants, &mut [], &mut [Undefined; 16], 128)
}

#[test]
fn lengths_and_truncation() {
    for opcode in 4..0xd6 {
        for prefix in [None, Some(0), Some(1), Some(2), Some(3)] {
            let mut bytes = Vec::from_iter(prefix);
            bytes.push(opcode);
            let scale = match prefix {
                None => 1,
                Some(0 | 2) => 2,
                _ => 4,
            };
            let size = OPCODES[opcode as usize].1[scale / 2] as usize;
            bytes.resize(usize::from(prefix.is_some()) + size, 0x55);
            let decoded = decode(&bytes, 0).unwrap();
            assert_eq!(decoded.scale, scale);
            assert_eq!(decoded.debug, prefix.is_some_and(|p| p > 1));
            assert_eq!(decoded.next, bytes.len());
            assert_eq!(decoded.operands.len(), size - 1);
            for end in 0..bytes.len() {
                assert_eq!(decode(&bytes[..end], 0), Err(Error::Truncated(0)));
            }
        }
    }
}

#[test]
fn mixed_operand_scales_and_short_stars() {
    // -257 into r15, then r0. Embedded feedback occupies just one byte.
    let bytes = [
        0, 0x0d, 0xff, 0xfe, 0xc6, 0, 0x1b, 0xea, 0xff, 0xf9, 0xff, 1, 0x0d, 0, 0, 1, 0, 0, 0x43,
        0xf9, 0xff, 7, 0xb9,
    ];
    assert_eq!(eval(&bytes, &[]), Ok(Number(-65793.0)));
    let mut args = [Undefined, Number(1.0)];
    let bytecode = Bytecode::new(&[1, 0x0d, 0, 0, 0, 128, 0x1a, 3, 0x0c, 0x0b, 3, 0xb9]).unwrap();
    assert_eq!(
        bytecode.run(&[], &mut args, &mut [], 5),
        Ok(Number(-2147483648.0))
    );
    assert_eq!(args[1], Number(-2147483648.0));
}

#[test]
fn branches_use_opcode_as_base() {
    assert_eq!(
        eval(&[0x0c, 0, 0x98, 4, 0, 0x11, 0xb9], &[]),
        Ok(Number(0.0))
    );
    let bytes = [0x0f, 0x9a, 0, 0x11, 0xb9];
    assert_eq!(eval(&bytes, &[Number(3.0)]), Ok(Null));
    assert_eq!(eval(&bytes, &[Number(2.0)]), Ok(Boolean(true)));
    assert_eq!(eval(&bytes, &[Number(2.5)]), Err(Error::InvalidConstant(0)));
}

#[test]
fn invalid_streams_fail_explicitly() {
    use Error::*;
    for (bytes, expected) in [
        (&[0x98, 3, 0, 0x0d, 1, 0, 0xb9][..], InvalidBranch(0)),
        (&[0x98, 1], InvalidBranch(0)),
        (&[0x97, 2, 0, 0], InvalidBranch(0)),
        (&[0x97, 0, 0, 0], StepLimit),
        (&[0x0b, 0xfa], InvalidRegister(-6)),
        (&[1, 0x0b, 0, 0, 0, 128], InvalidRegister(i32::MIN)),
        (&[0x13, 2], InvalidConstant(2)),
        (&[0x0d], Truncated(0)),
        (&[0x0c], Truncated(1)),
        (&[0, 0], InvalidOpcode(1)),
        (&[0xd6], InvalidOpcode(0)),
        (&[0xff], InvalidOpcode(0)),
        (&[0x0c, 0x60], ExpectedBoolean),
        (
            &[2, 0x0d, 0, 0],
            Unsupported {
                pc: 0,
                opcode: 0x0d,
            },
        ),
        (
            &[0xc3],
            Unsupported {
                pc: 0,
                opcode: 0xc3,
            },
        ),
    ] {
        assert_eq!(eval(bytes, &[]), Err(expected), "{bytes:x?}");
    }
}

#[test]
fn numeric_conversion_and_comparison() {
    for (text, n) in [
        (&b"\xa0 +4.25e1\r"[..], 42.5),
        (b"-0", -0.0),
        (b"", 0.0),
        (b"0x20000000000001", 9007199254740992.0),
        (b"0x20000000000003", 9007199254740996.0),
        (b"0x40000000000005", 18014398509481988.0),
        (b"0b110", 6.0),
        (b"0o777", 511.0),
        (b"Infinity", f64::INFINITY),
    ] {
        let Ok(Number(v)) = eval(&[0x13, 0, 0x80, 0, 0xb9], &[Latin1(text)]) else {
            panic!()
        };
        assert_eq!(v.to_bits(), n.to_bits());
    }
    for text in [&b"inf"[..], b"0x", b"-0x10", b"1e", b"0b2", b"1_0", b"\x85"] {
        assert!(matches!(eval(&[0x13,0,0x81,0,0xb9],&[Latin1(text)]),Ok(Number(v)) if v.is_nan()));
    }
    let compare = |a, b, op| eval(&[0x13, 0, 0xd5, 0x13, 1, op, 0xf9, 0, 0xb9], &[a, b]);
    assert_eq!(
        compare(Latin1(b"10"), Latin1(b"2"), 0x79),
        Ok(Boolean(true))
    );
    assert_eq!(
        compare(Latin1(b"10"), Number(2.0), 0x79),
        Ok(Boolean(false))
    );
    assert_eq!(compare(Null, Undefined, 0x77), Ok(Boolean(true)));
    assert_eq!(compare(Null, Undefined, 0x78), Ok(Boolean(false)));
    assert_eq!(
        compare(Boolean(false), Latin1(b"0"), 0x77),
        Ok(Boolean(true))
    );
    assert_eq!(
        compare(Number(f64::NAN), Number(f64::NAN), 0x78),
        Ok(Boolean(false))
    );
    assert_eq!(
        compare(Latin1(b"10"), Number(2.0), 0x42),
        Err(Error::StringConversion)
    );
    assert_eq!(eval(&[0x0f, 0x61, 0, 0xb9], &[]), Ok(Latin1(b"object")));
}

#[test]
#[ignore = "requires browser.dll 26.11.2.1267 or 26.11.3.960 Windows x64"]
fn opcode_table_matches_installed_dll() {
    use std::{
        fs::File,
        io::{Read, Seek, SeekFrom},
        path::PathBuf,
    };
    let dir = PathBuf::from(std::env::var_os("YANDEX_COMPAT_DIR").unwrap());
    let mut file = File::open(dir.join("browser.dll")).unwrap();
    let mut sizes = [0u8; 215 * 3];
    let (lengths_offset, handlers_offset, delta) = match dir.file_name().unwrap().to_str().unwrap()
    {
        "26.11.2.1267" => (0x11310eb0, 0x112a04b0, 0x1400),
        "26.11.3.960" => (0x1142ffa0, 0x113bf6e0 - 12 * 24, 0xa00),
        other => panic!("unsupported browser.dll version {other}"),
    };
    file.seek(SeekFrom::Start(lengths_offset)).unwrap();
    file.read_exact(&mut sizes).unwrap();
    for (i, (name, lengths)) in OPCODES.iter().enumerate() {
        assert_eq!(
            *lengths,
            [sizes[i], sizes[i + 215], sizes[i + 430]],
            "{name}"
        );
        if (0xc6..=0xd5).contains(&i) {
            assert_eq!(*name, format!("Star{}", 0xd5 - i));
        }
    }
    for (index, opcode) in (0..=0xc5).chain([0xd5, 0xd6]).enumerate() {
        let mut descriptor = [0u8; 24];
        let offset = handlers_offset + index as u64 * 24;
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.read_exact(&mut descriptor).unwrap();
        let pointer = u64::from_le_bytes(descriptor[..8].try_into().unwrap());
        let id = u16::from_le_bytes(descriptor[16..18].try_into().unwrap());
        assert_eq!(usize::from(id), 0x100 + opcode, "{index}");
        let name = if opcode == 0xd5 {
            "ShortStar"
        } else {
            OPCODES[opcode].0
        };
        let expected = format!("{name}Handler\0");
        let mut bytes = vec![0; expected.len()];
        file.seek(SeekFrom::Start(pointer - 0x180000000 - delta))
            .unwrap();
        file.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, expected.as_bytes(), "{index} {name}");
    }
}
