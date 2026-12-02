//! Parser for Valve's KeyValues text format (`.vdf`, `.acf`): quoted or bare strings, nested
//! `{ }` blocks, `//` comments, C-style escapes, a leading byte-order mark. Keys keep their file
//! order and may repeat; `[$WIN32]`-style conditions are skipped. Read-only: nothing writes VDF.

/// A value is either text or a block of ordered key/value pairs (keys may repeat).
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Str(String),
    Obj(Vec<(String, Value)>),
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            Value::Obj(_) => None,
        }
    }
    pub fn pairs(&self) -> &[(String, Value)] {
        match self {
            Value::Obj(v) => v,
            Value::Str(_) => &[],
        }
    }
    /// First child with this key (keys compare case-insensitively, like Steam does).
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.pairs().iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }
    /// All children with this key, in file order.
    pub fn all<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
        self.pairs().iter().filter(move |(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }
    pub fn str_of(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }
}

#[derive(Debug, PartialEq)]
enum Tok {
    Str(String),
    Open,
    Close,
    Eof,
}

struct Lexer {
    c: Vec<char>,
    i: usize,
}

const MAX_DEPTH: usize = 64;

impl Lexer {
    fn skip_ws(&mut self) {
        loop {
            while self.i < self.c.len() && (self.c[self.i].is_whitespace() || self.c[self.i] == '\u{feff}') {
                self.i += 1;
            }
            if self.c.get(self.i) == Some(&'/') && self.c.get(self.i + 1) == Some(&'/') {
                while self.i < self.c.len() && self.c[self.i] != '\n' {
                    self.i += 1;
                }
            } else {
                return;
            }
        }
    }

    fn next(&mut self) -> Result<Tok, String> {
        self.skip_ws();
        let Some(&ch) = self.c.get(self.i) else { return Ok(Tok::Eof) };
        match ch {
            '{' => {
                self.i += 1;
                Ok(Tok::Open)
            }
            '}' => {
                self.i += 1;
                Ok(Tok::Close)
            }
            '"' => {
                self.i += 1;
                let mut s = String::new();
                loop {
                    let Some(&c) = self.c.get(self.i) else { return Err("unterminated quoted string".into()) };
                    self.i += 1;
                    match c {
                        '"' => return Ok(Tok::Str(s)),
                        '\\' => {
                            let Some(&e) = self.c.get(self.i) else { return Err("unterminated escape".into()) };
                            self.i += 1;
                            match e {
                                'n' => s.push('\n'),
                                't' => s.push('\t'),
                                'r' => s.push('\r'),
                                'v' => s.push('\u{b}'),
                                'b' => s.push('\u{8}'),
                                'f' => s.push('\u{c}'),
                                'a' => s.push('\u{7}'),
                                '\\' | '"' | '\'' | '?' => s.push(e),
                                other => {
                                    s.push('\\');
                                    s.push(other);
                                }
                            }
                        }
                        c => s.push(c),
                    }
                }
            }
            _ => {
                let start = self.i;
                while self.i < self.c.len() {
                    let c = self.c[self.i];
                    if c.is_whitespace() || matches!(c, '{' | '}' | '"') {
                        break;
                    }
                    self.i += 1;
                }
                Ok(Tok::Str(self.c[start..self.i].iter().collect()))
            }
        }
    }

    /// `[$WIN32]`-style platform conditions after a value are ignored.
    fn skip_condition(&mut self) {
        let save = self.i;
        match self.next() {
            Ok(Tok::Str(s)) if s.starts_with('[') && s.ends_with(']') => {}
            _ => self.i = save,
        }
    }

    fn pairs(&mut self, depth: usize, top: bool) -> Result<Vec<(String, Value)>, String> {
        if depth > MAX_DEPTH {
            return Err("blocks nested too deeply".into());
        }
        let mut out = Vec::new();
        loop {
            match self.next()? {
                Tok::Eof if top => return Ok(out),
                Tok::Eof => return Err("missing closing brace".into()),
                Tok::Close if !top => return Ok(out),
                Tok::Close => return Err("unexpected closing brace".into()),
                Tok::Open => return Err("block without a name".into()),
                Tok::Str(key) => {
                    let mut t = self.next()?;
                    if matches!(&t, Tok::Str(s) if s.starts_with('[') && s.ends_with(']')) {
                        t = self.next()?;
                    }
                    match t {
                        Tok::Str(v) => {
                            self.skip_condition();
                            out.push((key, Value::Str(v)));
                        }
                        Tok::Open => {
                            let inner = self.pairs(depth + 1, false)?;
                            out.push((key, Value::Obj(inner)));
                        }
                        _ => return Err(format!("key \"{key}\" has no value")),
                    }
                }
            }
        }
    }
}

/// Parses KeyValues text into its top-level pairs (a layout file has one: `controller_mappings`).
pub fn parse(text: &str) -> Result<Value, String> {
    let mut lx = Lexer { c: text.chars().collect(), i: 0 };
    Ok(Value::Obj(lx.pairs(0, true)?))
}
