// ./src-tauri/src/core/ini_parser.rs
//! Minimal Switch INI parser and writer used by managed CFW configuration files.
//! Operational Notes: writes are atomic so a failed update cannot truncate an existing config.
use super::utils;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IniEntry {
    pub value: String,
    pub raw_value: String,
    pub enabled: bool,
    pub line_idx: usize,
    pub value_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwitchIni {
    pub path: PathBuf,
    pub raw_lines: Vec<String>,
    pub sections: HashMap<String, HashMap<String, IniEntry>>,
    pub sections_order: Vec<String>,
}

impl SwitchIni {
    pub fn parse<P: AsRef<Path>>(path: P) -> Result<Self> {
        let p = path.as_ref().to_path_buf();
        let content = fs::read_to_string(&p)?;
        Self::from_text(p, &content)
    }

    /// Parses INI text without touching the filesystem; `p` is only where `write` would save.
    pub fn from_text(p: PathBuf, content: &str) -> Result<Self> {
        let mut raw_lines: Vec<String> = content.lines().map(|s| s.to_string()).collect();
        // Ensure at least one line if empty
        if raw_lines.is_empty() {
            raw_lines.push(String::new());
        }

        let mut sections = HashMap::new();
        let mut sections_order = Vec::new();
        let mut current_section: Option<String> = None;

        for (idx, line) in raw_lines.iter().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }

            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                let name = trimmed[1..trimmed.len() - 1].to_string();
                current_section = Some(name.clone());
                if !sections.contains_key(&name) {
                    sections.insert(name.clone(), HashMap::new());
                    sections_order.push(name);
                }
                continue;
            }

            if let Some(section_name) = &current_section {
                let mut enabled = true;
                let mut parse_line = trimmed;

                if let Some(stripped) = trimmed.strip_prefix(';') {
                    enabled = false;
                    parse_line = stripped.trim();
                }

                if let Some(eq_idx) = parse_line.find('=') {
                    let key = parse_line[..eq_idx].trim().to_string();
                    let raw_val = parse_line[eq_idx + 1..].trim().to_string();

                    let (val, vtype) = Self::parse_switch_value(&raw_val);

                    sections.get_mut(section_name).unwrap().insert(
                        key,
                        IniEntry {
                            value: val,
                            raw_value: raw_val,
                            enabled,
                            line_idx: idx,
                            value_type: vtype,
                        },
                    );
                }
            }
        }

        Ok(Self {
            path: p,
            raw_lines,
            sections,
            sections_order,
        })
    }

    fn parse_switch_value(raw: &str) -> (String, Option<String>) {
        if let Some(bang_idx) = raw.find('!') {
            let vtype = &raw[..bang_idx];
            if matches!(vtype, "u8" | "u64" | "str") {
                return (raw[bang_idx + 1..].to_string(), Some(vtype.to_string()));
            }
        }
        (raw.to_string(), None)
    }

    pub fn get_value(&self, section: &str, key: &str) -> Option<&IniEntry> {
        self.sections.get(section).and_then(|s| s.get(key))
    }

    pub fn set_value(
        &mut self,
        section: &str,
        key: &str,
        value: &str,
        vtype: Option<&str>,
        enabled: bool,
    ) -> bool {
        if !self.sections.contains_key(section) {
            // The section is not in the file yet: write its header so the new
            // keys cannot attach themselves to whichever section happens to be last.
            if self
                .raw_lines
                .last()
                .is_some_and(|line| !line.trim().is_empty())
            {
                self.raw_lines.push(String::new());
            }
            self.raw_lines.push(format!("[{section}]"));
            self.sections.insert(section.to_string(), HashMap::new());
            self.sections_order.push(section.to_string());
        }

        let formatted_raw = match vtype {
            Some("u8") | Some("u64") => {
                // Parse the value as a number if possible to ensure clean hex formatting
                if let Ok(num) = value.parse::<u64>() {
                    format!("{}!0x{:x}", vtype.unwrap(), num)
                } else {
                    format!("{}!{}", vtype.unwrap(), value)
                }
            }
            Some(t) => format!("{}!{}", t, value),
            None => value.to_string(),
        };

        if let Some(entry) = self.sections.get_mut(section).unwrap().get_mut(key) {
            if entry.value == value
                && entry.enabled == enabled
                && entry.value_type.as_deref() == vtype
            {
                return false;
            }
            entry.value = value.to_string();
            entry.raw_value = formatted_raw.clone();
            entry.enabled = enabled;
            entry.value_type = vtype.map(|s| s.to_string());

            let prefix = if enabled { "" } else { "; " };
            self.raw_lines[entry.line_idx] = format!("{}{} = {}", prefix, key, formatted_raw);
            return true;
        }

        // New Key
        let line_idx = self.find_section_end(section);
        let prefix = if enabled { "" } else { "; " };
        let new_line = format!("{}{} = {}", prefix, key, formatted_raw);

        self.raw_lines.insert(line_idx, new_line);
        // Update indices
        for s in self.sections.values_mut() {
            for e in s.values_mut() {
                if e.line_idx >= line_idx {
                    e.line_idx += 1;
                }
            }
        }

        self.sections.get_mut(section).unwrap().insert(
            key.to_string(),
            IniEntry {
                value: value.to_string(),
                raw_value: formatted_raw,
                enabled,
                line_idx,
                value_type: vtype.map(|s| s.to_string()),
            },
        );
        true
    }

    /// Renames a key in place, keeping its value, position and commented state.
    /// Returns false when the old key is absent or the new key already exists.
    pub fn rename_key(&mut self, section: &str, old: &str, new: &str) -> bool {
        let Some(entries) = self.sections.get_mut(section) else {
            return false;
        };
        if entries.contains_key(new) {
            return false;
        }
        let Some(entry) = entries.remove(old) else {
            return false;
        };
        let prefix = if entry.enabled { "" } else { "; " };
        self.raw_lines[entry.line_idx] = format!("{prefix}{new} = {}", entry.raw_value);
        entries.insert(new.to_string(), entry);
        true
    }

    /// The file as text, with a trailing newline.
    pub fn to_text(&self) -> String {
        let mut text = self.raw_lines.join("\n");
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text
    }

    /// Appends raw lines (comments, blank lines) to the end of the file.
    pub fn push_lines(&mut self, lines: Vec<String>) {
        self.raw_lines.extend(lines);
    }

    /// Inserts a raw line at the end of an existing section's body.
    pub fn append_to_section(&mut self, section: &str, line: &str) {
        let index = self.find_section_end(section);
        self.raw_lines.insert(index, line.to_string());
        for entries in self.sections.values_mut() {
            for entry in entries.values_mut() {
                if entry.line_idx >= index {
                    entry.line_idx += 1;
                }
            }
        }
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.sections.contains_key(section)
    }

    /// Line index at which a new key for `section` should be inserted: the end of
    /// the section body, ahead of any blank lines that separate it from the next one.
    fn find_section_end(&self, section: &str) -> usize {
        let header = format!("[{section}]");
        let mut start = None;
        let mut end = self.raw_lines.len();
        for (idx, line) in self.raw_lines.iter().enumerate() {
            let t = line.trim();
            match start {
                None if t == header => start = Some(idx),
                Some(_) if t.starts_with('[') => {
                    end = idx;
                    break;
                }
                _ => {}
            }
        }
        if let Some(start) = start {
            while end > start + 1 && self.raw_lines[end - 1].trim().is_empty() {
                end -= 1;
            }
        }
        end
    }

    pub fn write(&self) -> Result<()> {
        let content = self.raw_lines.join("\n");
        utils::atomic_write(&self.path, content.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ini(name: &str, content: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "switch-sd-mgr-ini-{}-{name}.ini",
            std::process::id()
        ));
        fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn missing_section_gets_its_own_header_and_does_not_leak_into_other_entries() {
        let path = temp_ini(
            "leak",
            "[config]\nautoboot=1\n\n[My Custom Entry]\nfss0=atmosphere/package3\nemummcforce=1\n",
        );
        let mut ini = SwitchIni::parse(&path).unwrap();
        assert!(ini.set_value("Stock - sysMMC", "stock", "1", None, true));
        assert!(ini.set_value(
            "Stock - sysMMC",
            "icon",
            "bootloader/res/icon_switch.bmp",
            None,
            true
        ));
        ini.write().unwrap();

        let written = fs::read_to_string(&path).unwrap();
        let reparsed = SwitchIni::parse(&path).unwrap();
        let _ = fs::remove_file(&path);

        assert!(
            reparsed.get_value("My Custom Entry", "stock").is_none(),
            "{written}"
        );
        assert_eq!(
            reparsed.get_value("Stock - sysMMC", "stock").unwrap().value,
            "1"
        );
        assert_eq!(
            reparsed.get_value("Stock - sysMMC", "icon").unwrap().value,
            "bootloader/res/icon_switch.bmp"
        );
        assert!(written.contains("\n\n[Stock - sysMMC]\n"), "{written}");
        assert_eq!(reparsed.get_value("config", "autoboot").unwrap().value, "1");
    }

    #[test]
    fn new_key_in_existing_section_stays_inside_it_ahead_of_the_blank_separator() {
        let path = temp_ini("existing", "[config]\nautoboot=1\n\n[Other]\nkey=1\n");
        let mut ini = SwitchIni::parse(&path).unwrap();
        assert!(ini.set_value("config", "bootwait", "1", None, true));
        ini.write().unwrap();
        let written = fs::read_to_string(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert!(
            written.starts_with("[config]\nautoboot=1\nbootwait = 1\n\n[Other]"),
            "{written}"
        );
    }

    #[test]
    fn section_into_an_empty_file_starts_cleanly() {
        let path = temp_ini("empty", "");
        let mut ini = SwitchIni::parse(&path).unwrap();
        assert!(ini.set_value("exosphere", "debugmode", "1", None, true));
        ini.write().unwrap();
        let reparsed = SwitchIni::parse(&path).unwrap();
        let _ = fs::remove_file(&path);
        assert_eq!(
            reparsed.get_value("exosphere", "debugmode").unwrap().value,
            "1"
        );
        assert!(reparsed.has_section("exosphere"));
    }
}
