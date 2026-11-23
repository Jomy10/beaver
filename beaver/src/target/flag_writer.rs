pub struct FlagWriter {
    buffer: String
}

impl ToString for FlagWriter {
    fn to_string(&self) -> String {
        self.buffer.clone()
    }
}

impl Into<String> for FlagWriter {
    fn into(self) -> String {
        self.buffer
    }
}

impl FlagWriter {
    pub const fn new() -> Self {
        FlagWriter { buffer: String::new() }
    }

    pub fn as_str(&self) -> &str {
        &self.buffer
    }

    pub fn into_string(self) -> String {
        self.buffer
    }

    pub fn extend<'a, S: AsRef<str>>(&mut self, flags: impl Iterator<Item = S>) {
        for flag in flags {
            self.write_flag(flag);
        }
    }

    pub fn extend_from_slice(&mut self, flags: &[&str]) {
        for flag in flags {
            self.write_flag(flag);
        }
    }

    pub fn write_flag(&mut self, flag: impl AsRef<str>) {
        self.write_flag_impl(flag.as_ref());
    }

    fn write_flag_impl(&mut self, s: &str) {
        self.buffer.push_str(" \"");
        if s.contains("\"") {
            for c in s.chars() {
                if c == '"' {
                    self.buffer.push_str("\"");
                } else {
                    self.buffer.push(c);
                }
            }
        } else {
            self.buffer.push_str(s);
        }
        self.buffer.push('"');
    }
}
