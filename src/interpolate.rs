use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum InterpolateError {
    #[error("undefined variable: {0}")]
    Undefined(String),
    #[error("unterminated ${{ in '{0}'")]
    Unterminated(String),
}

/// Substitute `${VAR}` references in `s` using `vars`. Returns Err on undefined
/// or unterminated references. Bare `$` (not followed by `{`) is left as-is.
pub fn interpolate(s: &str, vars: &HashMap<String, String>) -> Result<String, InterpolateError> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '$' && chars.peek() == Some(&'{') {
            chars.next();
            let mut name = String::new();
            let mut closed = false;
            for nc in chars.by_ref() {
                if nc == '}' {
                    closed = true;
                    break;
                }
                name.push(nc);
            }
            if !closed {
                return Err(InterpolateError::Unterminated(s.to_string()));
            }
            match vars.get(&name) {
                Some(v) => out.push_str(v),
                None => return Err(InterpolateError::Undefined(name)),
            }
        } else {
            out.push(c);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn substitutes_known() {
        let v = vars(&[("PORT", "3124")]);
        assert_eq!(
            interpolate("http://localhost:${PORT}", &v).unwrap(),
            "http://localhost:3124"
        );
    }

    #[test]
    fn errors_on_undefined() {
        let v = vars(&[]);
        assert_eq!(
            interpolate("${X}", &v),
            Err(InterpolateError::Undefined("X".into()))
        );
    }

    #[test]
    fn passes_through_bare_dollar() {
        let v = vars(&[]);
        assert_eq!(interpolate("$5.00", &v).unwrap(), "$5.00");
    }

    #[test]
    fn unterminated_brace() {
        let v = vars(&[]);
        assert!(matches!(
            interpolate("${X", &v),
            Err(InterpolateError::Unterminated(_))
        ));
    }
}
