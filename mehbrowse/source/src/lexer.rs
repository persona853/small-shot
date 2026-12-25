//! Finds the import statements in a script, and makes import(...) go through __import.

/// The addresses a module needs before it can run, and the script with import( replaced.
pub fn scan(src: &str, base: &str) -> (Vec<String>, Option<String>) {
    let s = src.as_bytes();
    let (mut needs, mut cuts) = (vec![], vec![]);
    if !src.contains("import") && !src.contains("export") {
        return (needs, None);
    }
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80;
    let mut i = 0;
    let mut braces: Vec<bool> = vec![]; // true: this brace belongs to a ${ in a template
    let mut value = false; // was the last thing a value? then / divides
    let mut dot = false;
    // skip blanks and comments
    let skip = |mut i: usize| {
        loop {
            while i < s.len() && s[i].is_ascii_whitespace() {
                i += 1;
            }
            if s[i.min(s.len())..].starts_with(b"/*") {
                i = src[i + 2..].find("*/").map_or(s.len(), |k| i + 2 + k + 2);
            } else if s[i.min(s.len())..].starts_with(b"//") {
                i = src[i..].find('\n').map_or(s.len(), |k| i + k);
            } else {
                return i;
            }
        }
    };
    let string = |i: usize| -> usize {
        let q = s[i];
        let mut j = i + 1;
        while j < s.len() && s[j] != q && s[j] != b'\n' {
            j += if s[j] == b'\\' { 2 } else { 1 };
        }
        (j + 1).min(s.len())
    };
    // inside a template: up to its end or to the next ${
    let template = |mut j: usize, braces: &mut Vec<bool>| -> usize {
        while j < s.len() {
            match s[j] {
                b'\\' => j += 1,
                b'`' => return j + 1,
                b'$' if s.get(j + 1) == Some(&b'{') => {
                    braces.push(true);
                    return j + 2;
                }
                _ => {}
            }
            j += 1;
        }
        s.len()
    };
    while i < s.len() {
        let k = skip(i);
        if k != i {
            i = k;
            continue;
        }
        let c = s[i];
        match c {
            b'"' | b'\'' => {
                i = string(i);
                value = true;
            }
            b'`' => {
                let n = braces.len();
                i = template(i + 1, &mut braces);
                value = braces.len() == n;
            }
            b'{' => {
                braces.push(false);
                value = false;
                i += 1;
            }
            b'}' => {
                if braces.pop() == Some(true) {
                    let n = braces.len();
                    i = template(i + 1, &mut braces);
                    value = braces.len() == n;
                } else {
                    value = false;
                    i += 1;
                }
            }
            b'/' if !value => {
                let (mut j, mut class) = (i + 1, false);
                while j < s.len() && s[j] != b'\n' && (class || s[j] != b'/') {
                    match s[j] {
                        b'\\' => j += 1,
                        b'[' => class = true,
                        b']' => class = false,
                        _ => {}
                    }
                    j += 1;
                }
                i = j + 1;
                value = true;
            }
            _ if word(c) => {
                let from = i;
                while i < s.len() && word(s[i]) {
                    i += 1;
                }
                let w = &s[from..i];
                value = !matches!(w, b"return" | b"typeof" | b"case" | b"in" | b"of" | b"delete" | b"void" | b"throw" | b"new" | b"else" | b"do" | b"instanceof" | b"yield" | b"await");
                if dot {
                    dot = false;
                    continue;
                }
                let quoted = |j: usize| -> Option<String> {
                    let c = *s.get(j)?;
                    if c != b'"' && c != b'\'' {
                        return None;
                    }
                    Some(src.get(j + 1..string(j) - 1)?.to_string())
                };
                if w == b"import" {
                    let j = skip(i);
                    if s.get(j) == Some(&b'(') {
                        cuts.push((from, j + 1));
                        i = j + 1;
                        value = false;
                    } else if s.get(j) != Some(&b'.') && braces.is_empty() {
                        if let Some(at) = src[j..].find(['"', '\'', ';']).map(|k| j + k) {
                            if let Some(q) = quoted(at) {
                                needs.push(q);
                                i = string(at);
                            }
                        }
                    }
                } else if w == b"export" && braces.is_empty() {
                    let mut j = skip(i);
                    if s.get(j) == Some(&b'{') {
                        j = src[j..].find('}').map_or(s.len(), |k| j + k + 1);
                    } else if s.get(j) == Some(&b'*') {
                        j = src[j..].find("from").map_or(s.len(), |k| j + k);
                    } else {
                        continue;
                    }
                    j = skip(j);
                    if s[j.min(s.len())..].starts_with(b"from") {
                        if let Some(q) = quoted(skip(j + 4)) {
                            needs.push(q);
                        }
                    }
                }
                continue;
            }
            _ => {
                value = matches!(c, b')' | b']');
                i += 1;
                dot = c == b'.' && s.get(i) != Some(&b'.') && (i < 2 || s[i - 2] != b'.');
                continue;
            }
        }
        dot = false;
    }
    if cuts.is_empty() {
        return (needs, None);
    }
    let mut out = String::with_capacity(src.len() + cuts.len() * (base.len() + 8));
    let mut at = 0;
    for (a, b) in cuts {
        out += &src[at..a];
        out += "__import(";
        out += base;
        out += ",";
        at = b;
    }
    out += &src[at..];
    (needs, Some(out))
}

#[cfg(test)]
mod tests {
    use super::scan;
    #[test]
    fn finds() {
        let (n, r) = scan(r#"import a,{b as c} from "./x.js";import"y";export*from'z';export{q}from"w";export{k};const r=/["'`/]import("n")/g;let t=`a${import("dyn")}b`;x.import("no");/*import"c"*/export default 1/2;import.meta.url"#, "B");
        assert_eq!(n, ["./x.js", "y", "z", "w"]);
        assert!(r.unwrap().contains(r#"`a${__import(B,"dyn")}b`;x.import("no")"#));
        assert_eq!(scan("let a = 'import(1)'; b(c)/d/import2(3)", "B").1, None);
        assert_eq!(scan("()=>import('./a')", "'u'").1.unwrap(), "()=>__import('u','./a')");
    }
}
