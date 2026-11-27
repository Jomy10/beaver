pub trait FlagWriter {
    fn write_flag(&mut self, flag: impl AsRef<str>);

    fn extend<'a, S: AsRef<str>>(&mut self, flags: impl Iterator<Item = S>) {
        for flag in flags {
            self.write_flag(flag);
        }
    }

    fn extend_from_slice(&mut self, flags: &[&str]) {
        for flag in flags {
            self.write_flag(flag);
        }
    }
}

pub struct StringFlagWriter {
    buffer: String
}

impl ToString for StringFlagWriter {
    fn to_string(&self) -> String {
        self.buffer.clone()
    }
}

impl Into<String> for StringFlagWriter {
    fn into(self) -> String {
        self.buffer
    }
}

impl StringFlagWriter {
    pub const fn new() -> Self {
        StringFlagWriter { buffer: String::new() }
    }

    pub fn as_str(&self) -> &str {
        &self.buffer
    }

    pub fn into_string(self) -> String {
        self.buffer
    }
}

impl FlagWriter for StringFlagWriter {
    fn write_flag(&mut self, flag: impl AsRef<str>) {
        self.buffer.push_str(" \"");
        if flag.as_ref().contains("\"") {
            for c in flag.as_ref().chars() {
                if c == '"' {
                    self.buffer.push_str("\"");
                } else {
                    self.buffer.push(c);
                }
            }
        } else {
            self.buffer.push_str(flag.as_ref());
        }
        self.buffer.push('"');
    }
}

pub struct VecFlagWriter {
    buffer: Vec<String>
}

impl VecFlagWriter {
    pub const fn new() -> Self {
        Self { buffer: Vec::new() }
    }

    pub fn as_slice(&self) -> &[String] {
        &self.buffer
    }
}

impl FlagWriter for VecFlagWriter {
    fn write_flag(&mut self, flag: impl AsRef<str>) {
        self.buffer.push(flag.as_ref().to_string());
    }
}
