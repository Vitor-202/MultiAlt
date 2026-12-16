// INI dos usuários (RAMSettings.ini e RAMTheme.ini). Regras do formato no
// spec B13, §2: o que se lê e o que se grava é contrato, os arquivos já existem
// no disco de muita gente.

/// Nome antigo da seção principal; ao ler, vira o atual (as duas se juntam).
const LEGACY_SECTION_NAME: &str = "RBX Alt Manager";
const CURRENT_SECTION_NAME: &str = "Roblox Account Manager";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IniProperty {
    pub name: String,
    pub value: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IniSection {
    pub name: String,
    pub comment: Option<String>,
    properties: Vec<IniProperty>,
}

impl IniSection {
    fn empty(name: &str) -> Self {
        IniSection {
            name: name.to_string(),
            comment: None,
            properties: Vec::new(),
        }
    }

    fn find(&self, key: &str) -> Option<usize> {
        self.properties.iter().position(|p| p.name == key)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.find(key).map(|i| self.properties[i].value.as_str())
    }

    pub fn exists(&self, key: &str) -> bool {
        self.find(key).is_some()
    }

    pub fn get_bool(&self, key: &str) -> bool {
        matches!(self.get(key), Some("true"))
    }

    pub fn get_int(&self, key: &str) -> i64 {
        self.get(key).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    pub fn get_float(&self, key: &str) -> f64 {
        self.get(key).and_then(|v| v.parse().ok()).unwrap_or(0.0)
    }

    /// Valor em branco (ou só espaços) apaga a chave. O resto é guardado como
    /// veio; quem apara é a próxima leitura do arquivo.
    pub fn set(&mut self, key: &str, value: &str, comment: Option<&str>) {
        if value.trim().is_empty() {
            self.remove(key);
            return;
        }
        match self.find(key) {
            Some(i) => {
                let slot = &mut self.properties[i];
                slot.value = value.to_string();
                if let Some(c) = comment {
                    slot.comment = Some(c.to_string());
                }
            }
            None => self.properties.push(IniProperty {
                name: key.to_string(),
                value: value.to_string(),
                comment: comment.map(str::to_string),
            }),
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.properties.retain(|p| p.name != key);
    }

    pub fn to_map(&self) -> HashMap<String, String> {
        let mut flat = HashMap::with_capacity(self.properties.len());
        for prop in &self.properties {
            flat.insert(prop.name.clone(), prop.value.clone());
        }
        flat
    }

    fn is_blank(&self) -> bool {
        self.properties.is_empty()
    }

    fn render_into(&self, out: &mut String) {
        if let Some(c) = &self.comment {
            out.push_str(&format!("# {c}\n"));
        }
        out.push_str(&format!("[{}]\n", self.name));
        for p in &self.properties {
            if let Some(c) = &p.comment {
                out.push_str(&format!("# {c}\n"));
            }
            out.push_str(&p.name);
            out.push('=');
            out.push_str(&p.value);
            out.push('\n');
        }
        out.push('\n');
    }
}

/// Seções na ordem do arquivo (as criadas depois vão para o fim).
#[derive(Debug, Clone)]
pub struct IniFile {
    sections: Vec<IniSection>,
}

impl Default for IniFile {
    fn default() -> Self {
        Self::new()
    }
}

impl IniFile {
    pub fn new() -> Self {
        IniFile { sections: Vec::new() }
    }

    fn index_of(&self, name: &str) -> Option<usize> {
        self.sections.iter().position(|s| s.name == name)
    }

    /// A seção pedida, criada no fim do arquivo se ainda não existe.
    pub fn section(&mut self, name: &str) -> &mut IniSection {
        let at = match self.index_of(name) {
            Some(i) => i,
            None => {
                self.sections.push(IniSection::empty(name));
                self.sections.len() - 1
            }
        };
        &mut self.sections[at]
    }

    /// Apaga a seção inteira (e devolve se ela existia).
    pub fn remove_section(&mut self, name: &str) -> bool {
        match self.index_of(name) {
            Some(i) => {
                self.sections.remove(i);
                true
            }
            None => false,
        }
    }

    pub fn get_section(&self, name: &str) -> Option<&IniSection> {
        self.index_of(name).map(|i| &self.sections[i])
    }

    /// Junta o texto às seções em memória. Comentários e linhas que não são
    /// `chave=valor` dentro de uma seção somem.
    fn parse(&mut self, text: &str) {
        // Editores como o Bloco de Notas antigo põem um BOM UTF-8 no começo;
        // sem tirá-lo, o primeiro cabeçalho não seria reconhecido.
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut current: Option<String> = None;
        for raw in text.split('\n') {
            let line = raw.strip_suffix('\r').unwrap_or(raw).trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            if line.len() >= 2 && line.starts_with('[') && line.ends_with(']') {
                let inner = &line[1..line.len() - 1];
                let name = if inner == LEGACY_SECTION_NAME { CURRENT_SECTION_NAME } else { inner };
                self.section(name);
                current = Some(name.to_string());
                continue;
            }
            let Some(section) = current.as_deref() else { continue };
            let Some((left, right)) = line.split_once('=') else { continue };
            let (key, value) = (left.trim(), right.trim());
            if key.is_empty() || value.is_empty() {
                continue;
            }
            self.section(section).set(key, value, None);
        }
    }

    /// O arquivo inteiro de novo, sem BOM, com `\n`. Seção vazia não aparece.
    fn render(&self) -> String {
        let mut out = String::new();
        for s in self.sections.iter().filter(|s| !s.is_blank()) {
            s.render_into(&mut out);
        }
        out
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        fs::write(path, self.render()).map_err(|e| format!("Failed to save INI file: {e}"))
    }

    pub fn to_map(&self) -> HashMap<String, HashMap<String, String>> {
        let mut all = HashMap::with_capacity(self.sections.len());
        for section in &self.sections {
            all.insert(section.name.clone(), section.to_map());
        }
        all
    }

    /// Arquivo ausente ou ilegível = INI vazio.
    #[cfg(test)]
    pub fn load(path: &Path) -> IniFile {
        let mut ini = IniFile::new();
        if let Ok(text) = fs::read_to_string(path) {
            ini.parse(&text);
        }
        ini
    }
}

#[cfg(test)]
mod ini_tests {
    use super::*;

    fn parsed(text: &str) -> IniFile {
        let mut ini = IniFile::new();
        ini.parse(text);
        ini
    }

    #[test]
    fn a_byte_order_mark_does_not_hide_the_first_section() {
        let ini = parsed("\u{feff}[General]\r\nAccountJoinDelay=30\r\n[Login]\r\nStealthMode=false\r\n");
        assert_eq!(ini.get_section("General").and_then(|s| s.get("AccountJoinDelay")), Some("30"));
        assert_eq!(ini.get_section("Login").and_then(|s| s.get("StealthMode")), Some("false"));
        assert_eq!(ini.to_map().len(), 2);
    }

    #[test]
    fn the_legacy_section_name_reads_as_the_current_one_and_merges() {
        let ini = parsed("[RBX Alt Manager]\nA=1\n[Roblox Account Manager]\nB=2\n");
        let s = ini.get_section("Roblox Account Manager").unwrap();
        assert_eq!((s.get("A"), s.get("B")), (Some("1"), Some("2")));
        assert!(ini.get_section("RBX Alt Manager").is_none());
    }

    #[test]
    fn section_typed_readers_fall_back_to_zero() {
        let ini = parsed("[S]\nn=12\nf=2.5\nb=TRUE\nbad=x\n");
        let s = ini.get_section("S").unwrap();
        assert_eq!((s.get_int("n"), s.get_int("bad")), (12, 0));
        assert_eq!((s.get_float("f"), s.get_float("missing")), (2.5, 0.0));
        assert!(!s.get_bool("b"), "only the literal `true`");
        assert!(s.exists("bad") && !s.exists("missing"));
    }
}

#[cfg(test)]
mod ini_structure_tests {
    use super::*;

    #[test]
    fn headers_keep_inner_spaces_and_comments_need_the_first_column() {
        let ini = parsed_text("[ A ]\nk = v # not a comment\n  ; gone\n[]\nx=1\n");
        assert_eq!(ini.get_section(" A ").and_then(|s| s.get("k")), Some("v # not a comment"));
        assert_eq!(ini.get_section("").and_then(|s| s.get("x")), Some("1"));
    }

    #[test]
    fn a_replaced_key_keeps_its_place_and_its_comment() {
        let mut ini = IniFile::new();
        ini.section("S").set("a", "1", Some("first"));
        ini.section("S").set("b", "2", None);
        ini.section("S").set("a", "3", None);
        assert_eq!(ini.render(), "[S]\n# first\na=3\nb=2\n\n");
        ini.section("S").set("a", "4", Some("second"));
        assert_eq!(ini.render(), "[S]\n# second\na=4\nb=2\n\n");
    }

    #[test]
    fn section_comment_is_written_above_the_header() {
        let mut ini = IniFile::new();
        ini.section("S").comment = Some("about S".into());
        ini.section("S").set("k", "v", None);
        assert_eq!(ini.render(), "# about S\n[S]\nk=v\n\n");
        assert_eq!(IniFile::new().render(), "");
    }

    fn parsed_text(text: &str) -> IniFile {
        let mut ini = IniFile::new();
        ini.parse(text);
        ini
    }
}
