//! Optional local evidence check. The dumpbin archive is not redistributed.
#![cfg(all(windows, target_arch = "x86_64"))]

use flate2::read::GzDecoder;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::mem::{offset_of, size_of};
use yandex_browser_port::install_descriptor::InstallDescriptor;
use yandex_browser_port::install_details::InstallDetailsPayload;
use yandex_browser_port::main_delegate::{chrome_main_result, MainDelegate, MainParams};
use yandex_browser_port::startup_clock::StartupTimes;
use yandex_browser_port::v8_ignition::OPCODES;

#[test]
#[ignore = "requires target/browser.dll.asm.gz for 26.11.2.1267"]
fn v8_bytecode_matches_local_listing() {
    let mut at = listing();
    assert_eq!(at(0x5032dbb), "lea rbx,[00000001913122B0h]");
    let jump_loop = OPCODES.iter().position(|op| op.0 == "JumpLoop").unwrap();
    assert_eq!(at(0x5032dea), format!("cmp cl,{jump_loop:X}h"));
    assert_eq!(at(0x5032df3), format!("cmp cl,0{:X}h", OPCODES.len() - 1));
    assert_eq!(at(0x5032e11), "shr eax,1");
    assert_eq!(at(0x5032e13), format!("imul rax,rax,0{:X}h", OPCODES.len()));
    assert_eq!(at(0x5032e1d), "movzx edx,byte ptr [rcx+rax]");
    assert_eq!(at(0x5032e21), "add rdx,qword ptr [rsi+0000000000000230h]");
    assert_eq!(at(0x5032e44), "cmp ecx,3");
    assert_eq!(at(0x5032e49), "shl ecx,3");
    assert_eq!(at(0x5032e4c), "mov r8d,4020402h");
    assert_eq!(at(0x5032e52), "shr r8d,cl");
    assert_eq!(at(0x5032e55), "mov byte ptr [rsi+0000000000000239h],r8b");
    assert_eq!(at(0x5032e5c), "lea r9,[rdx+1]");
    assert_eq!(at(0x5032e67), "mov cl,byte ptr [rdx+1]");
    assert_eq!(at(0x5231240), format!("imul r10,r10,0{:X}h", OPCODES.len()));
    let star15 = OPCODES.iter().position(|op| op.0 == "Star15").unwrap();
    assert_eq!(at(0x5f22c0f), format!("cmp bl,0{star15:X}h"));
    assert_eq!(
        at(0x5f22c18),
        "mov qword ptr [r11+rbx*8+FFFFFFFFFFFFF920h],rax"
    );
    assert_eq!(at(0x5f22c20), "add r9,1");
    assert_eq!(at(0x5f22c24), "movzx r11d,byte ptr [r12+rdx+4]");
}

#[test]
#[ignore = "requires target/browser.dll.asm.gz for 26.11.2.1267"]
fn windows_argument_processing_in_browser_dll() {
    let mut at = listing();
    assert_eq!(at(0xd060e9), "call 0000000180D061E0");
    assert_eq!(at(0xd0631f), "call 0000000180D063B0");
    assert_eq!(at(0xd0635e), "call 0000000185A1B5E0");
    assert_eq!(at(0xd06401), "mov r8d,3");
    assert_eq!(at(0xd06407), "call 0000000180D07400");
    assert_eq!(at(0x5a1b94c), "call 0000000180D07400");
    assert_eq!(at(0x5a1ba92), "call 000000018587F730");
    assert_eq!(at(0x5a1bae7), "cmp word ptr [rax],2Dh");
    assert_eq!(at(0x5a1bafc), "cmp word ptr [r8+2],2Dh");
    assert_eq!(at(0x5a1bb23), "cmp word ptr [r9],3Dh");
    assert_eq!(at(0x5a1bb67), "cmp r10,0Fh");
    assert_eq!(at(0x5a1bbc7), "cmp r8w,2Dh");
    assert_eq!(at(0x5a1bbdd), "cmp r8w,2Fh");
    let comparisons = [
        0x5a1bbea, 0x5a1bbf5, 0x5a1bc01, 0x5a1bc0d, 0x5a1bc19, 0x5a1bc25, 0x5a1bc31, 0x5a1bc3d,
        0x5a1bc49, 0x5a1bc55, 0x5a1bc61, 0x5a1bc6d, 0x5a1bc79, 0x5a1bc85, 0x5a1bc91,
    ];
    for (rva, ch) in comparisons.into_iter().zip(b"single-argument") {
        assert!(at(rva).ends_with(&format!("],{ch:X}h")), "RVA {rva:x}");
    }
    assert_eq!(at(0x5a1bcaa), "call 000000018B56F940");
    assert_eq!(at(0x5a1bdc5), "cmp word ptr [r8],2Dh");
    assert_eq!(at(0x5a1bddb), "cmp word ptr [rcx+2],2Dh");
    assert_eq!(at(0xb56f98b), "cmp word ptr [rcx+rdx],20h");
    assert_eq!(at(0xb56f9f5), "cmp dx,22h");
    assert_eq!(at(0xb56fa4f), "call 000000018B56FD90");
    assert_eq!(at(0xb56fa6f), "inc rcx");
    assert_eq!(at(0xb56fa7f), "mov byte ptr [rdi+10h],1");
}

fn listing() -> impl FnMut(usize) -> String {
    let source = File::open(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../target/browser.dll.asm.gz"
    ))
    .unwrap();
    let mut input = BufReader::with_capacity(128 * 1024, GzDecoder::new(source));
    let mut line = Vec::new();
    let mut version_seen = false;
    move |rva: usize| {
        let address = format!("  {:016X}: ", 0x180000000 + rva);
        loop {
            line.clear();
            assert!(
                input.read_until(b'\n', &mut line).unwrap() > 0,
                "missing {address}"
            );
            if !version_seen && line.starts_with(b"Dump of file ") {
                version_seen = line.ends_with(b"\\26.11.2.1267\\browser.dll\r\n");
            }
            if line.starts_with(address.as_bytes()) {
                assert!(version_seen);
                return std::str::from_utf8(&line[39..])
                    .unwrap()
                    .split_ascii_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
            }
        }
    }
}

#[test]
#[ignore = "requires target/browser.dll.asm.gz for 26.11.2.1267"]
fn chrome_main_matches_local_listing() {
    let mut at = listing();
    assert_eq!(at(0xd05645), "call 0000000180D066E0");
    for (rva, offset, reg) in [
        (0xd05669, offset_of!(MainParams, delegate), "rbx"),
        (0xd0572b, offset_of!(MainParams, arg1), "rdi"),
        (0xd0574a, offset_of!(MainParams, arg2), "rsi"),
    ] {
        assert_eq!(
            at(rva),
            format!("mov qword ptr [rsp+{:016X}h],{reg}", 0xb0 + offset)
        );
    }
    assert_eq!(
        at(0xd05774),
        format!(
            "cmp qword ptr [rdi],{:X}h",
            size_of::<InstallDetailsPayload>()
        )
    );
    assert_eq!(at(0xd05793), "cmp rax,0Fh");
    assert_eq!(
        at(0xd057bf),
        format!("cmp qword ptr [rax],{:X}h", size_of::<InstallDescriptor>())
    );
    assert_eq!(at(0xd057d0), "call 0000000180D05DE0");
    assert_eq!(at(0xd058ad), "xor ebx,ebx");
    assert_eq!(at(0xd0590b), "lea ecx,[rax-23h]");
    assert_eq!(at(0xd0590e), "cmp ecx,2");
    assert_eq!(at(0xd05911), "mov esi,eax");
    assert_eq!(at(0xd05913), "cmovb esi,ebx");
    assert_eq!(at(0xd05916), "cmp eax,18h");
    assert_eq!(at(0xd05919), "cmove esi,ebx");
    assert_eq!(at(0xd0591c), "cmp eax,26h");
    assert_eq!(at(0xd0591f), "cmove esi,ebx");
    for eax in -1024i32..=1024 {
        let zero = (eax.wrapping_sub(0x23) as u32) < 2 || eax == 0x18 || eax == 0x26;
        assert_eq!(chrome_main_result(eax), if zero { 0 } else { eax });
    }
    assert_eq!(at(0xd05e92), "call 0000000180D05ED0");
    assert_eq!(at(0xd05f13), "mov r8d,3");
    assert_eq!(at(0xd05f19), "call 0000000180D07400");
    assert_eq!(at(0xd05f24), "cmp qword ptr [rbx+8],0");
    assert_eq!(at(0xd05f29), "je 0000000180D06169");
    assert_eq!(at(0xd05f77), "mov rcx,qword ptr [rbx]");
    assert_eq!(at(0xd05f7a), "lea rdx,[rsp+5Ch]");
    assert_eq!(at(0xd05f7f), "call qword ptr [0000000192A4A8A8h]");
    assert_eq!(at(0xd060e9), "call 0000000180D061E0");
    assert_eq!(at(0xd066fe), "lea rax,[0000000190857140h]");
    assert_eq!(at(0xd0671e), "lea rax,[0000000190B3A7B8h]");
    assert_eq!(at(0xd0672d), "mov ecx,8");
    assert_eq!(at(0xd0677f), "mov qword ptr [rsi+58h],rbx");
    assert_eq!(
        at(0xd06785),
        format!(
            "mov qword ptr [rsi+{:X}h],rax",
            size_of::<MainDelegate>() - 8
        )
    );
    let times = 0x192c1fd08_usize;
    assert_eq!(
        at(0xd067e9),
        format!(
            "movups xmmword ptr [{:016X}h],xmm0",
            times + offset_of!(StartupTimes, launcher_arg4)
        )
    );
    assert_eq!(at(0xd067f6), "je 0000000180D068B8");
    let store = |off| format!("mov qword ptr [{:016X}h],rax", times + off);
    assert_eq!(at(0xd067fc), store(offset_of!(StartupTimes, launcher_arg3)));
    assert_eq!(at(0xd06836), "je 0000000180D06852");
    assert_eq!(
        at(0xd0684b),
        store(offset_of!(StartupTimes, process_creation_ticks))
    );
    assert_eq!(at(0xd06852), "test rdi,rdi");
    assert_eq!(at(0xd06855), "setne dl");
    assert_eq!(
        at(0xd06873),
        store(offset_of!(StartupTimes, constructor_time))
    );
    assert_eq!(at(0xd0740f), "mov r10,100003E00h");
    assert_eq!(at(0xd07419), "mov r11,80000000000083h");
    assert_eq!(at(0xd07423), "test r8b,1");
    assert_eq!(at(0xd07472), "cmp ebx,0Bh");
    assert_eq!(at(0xd07483), "cmp r14d,37h");
    assert_eq!(at(0xd074d4), "test r8b,2");
    assert_eq!(at(0xd0755b), "cmp r8d,3000h");
}

#[test]
#[ignore = "requires target/browser.dll.asm.gz for 26.11.2.1267"]
fn v8_date_matches_local_listing() {
    let mut at = listing();
    assert_eq!(
        at(0x571fc29),
        "cmp dword ptr [rsi+0000000000000308h],7FFFFFF5h"
    );
    assert_eq!(at(0x571fc39), "mov rdx,qword ptr [rsi+0000000000000310h]");
    assert_eq!(at(0x571fc64), "mov dword ptr [rdx+14h],eax");
    assert_eq!(at(0x571fea1), "mov r9d,20h");
    assert_eq!(at(0x571fec0), "add r10,18h");
    assert_eq!(at(0x571fefe), "mov qword ptr [rsi+0000000000000318h],rcx");
    assert_eq!(at(0x57200fd), "mov ebx,61D8D400h");
    for rva in [0x5720331, 0x57203ac, 0x5720405, 0x572045e] {
        assert_eq!(at(rva), "sar rbx,1");
    }
    assert_eq!(at(0x572049b), "mov rdx,rdi");
    assert_eq!(at(0x57204a1), "call 0000000186231A70");
    assert_eq!(at(0x5722926), "cvttsd2si eax,xmm3");
    assert_eq!(at(0x5722967), "cmovns ecx,r8d");
    assert_eq!(at(0x572296b), "lea r8d,[r10+0000000000061A7Fh]");
    assert_eq!(at(0x5722972), "imul edx,r8d,16Dh");
    assert_eq!(at(0x57229d8), "add eax,0F73FC35Dh");
    assert_eq!(at(0x57ad1ba), "call 000000018571FBF0");
    assert_eq!(at(0x57ad239), "imul r10d,edx,0FAD9A400h");
    for (rva, offset, reg) in [
        (0x57ad329, 0x14, "r8d"),
        (0x57ad32d, 0x18, "r9d"),
        (0x57ad338, 0x1c, "eax"),
        (0x57ad33b, 0x20, "edx"),
        (0x57ad340, 0x24, "ecx"),
        (0x57ad346, 0x28, "r10d"),
        (0x57ad34d, 0x2c, "r11d"),
    ] {
        assert_eq!(at(rva), format!("mov dword ptr [rsi+{offset:X}h],{reg}"));
    }
    assert_eq!(at(0x57ad5bd), "cmp byte ptr [rcx+0000000000000324h],1");
    assert_eq!(at(0x57ad5e2), "cmp esi,0FFFFFFE4h");
    assert_eq!(at(0x57ad64f), "mov dword ptr [rcx+0000000000000328h],edx");
    assert_eq!(at(0x57ad66f), "lea r10d,[rdx+0000000008C03E10h]");
    assert_eq!(at(0x57ad699), "imul r10d,r10d,23AB1h");
    assert_eq!(at(0x57ad6ce), "imul r10d,r10d,8EACh");
    assert_eq!(at(0x57ad6fe), "imul r10d,r10d,5B5h");
    assert_eq!(at(0x57ad72b), "imul r10d,r15d,16Dh");
    assert_eq!(at(0x57ad743), "add ebp,0FFF9E580h");
}
