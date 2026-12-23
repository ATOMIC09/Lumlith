//! Reading which DLLs a Windows program imports.

/// The DLLs named in the import tables of a 64-bit program, or `None` if it is not one.
pub fn imports(program: &[u8]) -> Option<Vec<String>> {
    let word = |at: usize| Some(u16::from_le_bytes(*program.get(at..)?.first_chunk()?));
    let long = |at: usize| Some(u32::from_le_bytes(*program.get(at..)?.first_chunk()?) as usize);
    let header = long(0x3C)?;
    if program.get(header..header + 4)? != b"PE\0\0" {
        return None;
    }
    let sections = usize::from(word(header + 6)?);
    let optional = header + 24;
    // The mark of the 64-bit form.
    if word(optional)? != 0x20B {
        return None;
    }
    let table = optional + usize::from(word(header + 20)?);
    // Where an address of the loaded program lies in the file.
    let offset = |address: usize| {
        (0..sections).find_map(|i| {
            let section = table + i * 40;
            let start = long(section + 12)?;
            let within = address.checked_sub(start)?;
            (within < long(section + 16)?).then_some(long(section + 20)? + within)
        })
    };
    let directories = long(optional + 108)?;
    let mut names = Vec::new();
    // The imports (entry 1) and the delayed imports (entry 13): their place in the list of
    // directories, the size of one record and where it holds the name.
    for (directory, size, name_at) in [(1, 20, 12), (13, 32, 4)] {
        if directory >= directories {
            continue;
        }
        let address = long(optional + 112 + directory * 8)?;
        if address == 0 {
            continue;
        }
        let mut record = offset(address)?;
        // A record without a name ends the list.
        while long(record + name_at)? != 0 {
            let name = program.get(offset(long(record + name_at)?)?..)?;
            let name = name.split(|&b| b == 0).next()?;
            names.push(String::from_utf8_lossy(name).into_owned());
            record += size;
        }
    }
    Some(names)
}

/// True for a DLL that comes with the C runtime and not with every Windows.
pub fn of_the_c_runtime(dll: &str) -> bool {
    let dll = dll.to_ascii_lowercase();
    ["vcruntime", "msvcp", "api-ms-win-crt"]
        .iter()
        .any(|start| dll.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(windows, target_env = "msvc", target_pointer_width = "64"))]
    #[test]
    fn imports_of_this_test() {
        let program = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        let dlls = imports(&program).unwrap();
        assert!(dlls.iter().any(|d| d.eq_ignore_ascii_case("kernel32.dll")));
    }

    #[test]
    fn names_of_the_runtime() {
        assert!(of_the_c_runtime("VCRUNTIME140.dll"));
        assert!(of_the_c_runtime("api-ms-win-crt-heap-l1-1-0.dll"));
        assert!(!of_the_c_runtime("api-ms-win-core-synch-l1-2-0.dll"));
        assert!(!of_the_c_runtime("KERNEL32.dll"));
        assert_eq!(imports(b"not a program"), None);
    }
}
