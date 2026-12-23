use std::{env, fs, path::Path};

fn rtf(chinese: &str, english: &str) -> String {
    let mut text = String::from(
        "{\\rtf1\\ansi\\ansicpg1252\\uc1\\deff0{\\fonttbl{\\f0\\fnil Helvetica;}}\\f0\\fs24 ",
    );
    let lines = ["English version follows the Chinese text.", ""]
        .into_iter()
        .chain(chinese.trim_end_matches('\n').split('\n'))
        .chain(["", ""])
        .chain(english.trim_end_matches('\n').split('\n'));
    for line in lines {
        for character in line.chars() {
            match character {
                '\\' | '{' | '}' => {
                    text.push('\\');
                    text.push(character);
                }
                _ if character.is_ascii() => text.push(character),
                _ => {
                    for unit in character.encode_utf16(&mut [0; 2]) {
                        text += &format!("\\u{}?", *unit as i16);
                    }
                }
            }
        }
        text += "\\par\n";
    }
    text + "}\n"
}

fn installer(manifest: &Path) {
    let source = manifest.join("installer");
    println!("cargo:rerun-if-changed={}", source.display());
    let output = manifest.join("gen").join("installer");
    fs::create_dir_all(&output).unwrap();
    let read = |name: &str| {
        fs::read_to_string(source.join(name))
            .unwrap()
            .replace("\r\n", "\n")
    };
    let write = |name: &str, text: String| {
        let path = output.join(name);
        if fs::read_to_string(&path).ok().as_ref() != Some(&text) {
            fs::write(path, text).unwrap();
        }
    };
    let chinese = read("Privacy-zh-TW.txt");
    let english = read("Privacy-en.txt");
    write(
        "Privacy.rtf",
        rtf(chinese.trim_start_matches('\u{feff}'), &english),
    );
    write("Privacy-zh-TW.txt", chinese);
    write("Privacy-en.txt", english);
    write("PrivacyHooks.nsh", read("PrivacyHooks.nsh"));
    write("UninstallData.ps1", read("UninstallData.ps1"));
}

fn main() {
    installer(Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()));
    tauri_build::build();
}
