// Builds the list of photos in public/img into the program, for hosts where public/ is not next to the program
// (on Vercel the static files are served by the CDN, so the function cannot read that folder).
use std::fs;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=public/img");
    println!("cargo:rerun-if-changed=public/img/crops");
    println!("cargo:rerun-if-changed=public/img/pests");
    println!("cargo:rerun-if-changed=public/img/diseases");
    println!("cargo:rerun-if-changed=public/img/crop-photos.json");
    println!("cargo:rerun-if-changed=lib/agri-data.json");
    let mut files = String::from("pub static EMBED_FILES: &[(&str, &str, u64)] = &[\n");
    for sub in ["crops", "pests", "diseases"] {
        let dir = Path::new("public/img").join(sub);
        let mut list: Vec<(String, u64)> = match fs::read_dir(&dir) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.metadata().map(|m| m.len()).unwrap_or(0)))
                .collect(),
            Err(_) => vec![],
        };
        list.sort();
        for (name, size) in list {
            files.push_str(&format!("    ({:?}, {:?}, {}),\n", sub, name, size));
        }
    }
    files.push_str("];\n");
    let chosen = fs::read_to_string("public/img/crop-photos.json").unwrap_or_else(|_| "{}".into());
    files.push_str(&format!("pub static EMBED_CHOSEN: &str = {:?};\n", chosen));
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("img_index.rs");
    fs::write(out, files).unwrap();
}
