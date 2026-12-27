use serde_json::Value;

const SECRET_PARTS: [&str; 14] = [
    "token",
    "passw",
    "secret",
    "uuid",
    "unikey",
    "dsm_unique",
    "login_user",
    "user_name",
    "username",
    "account",
    "access_key",
    "host_ip",
    "_sid",
    "session",
];

/// Masks passwords, tokens, accounts and device IPs at any depth.
pub fn redact(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, item) in map.iter_mut() {
                let key = key.to_lowercase();
                let secret = key == "sid" || SECRET_PARTS.iter().any(|part| key.contains(part));
                if secret && !item.is_null() && item != "" {
                    *item = "***".into();
                } else {
                    redact(item);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn hides_secrets_at_any_depth() {
        let mut value =
            json!({"devices": [{"agent_token": "a", "host_ip": "1", "host_name": "PC"}]});
        redact(&mut value);
        assert_eq!(
            value,
            json!({"devices": [{"agent_token": "***", "host_ip": "***", "host_name": "PC"}]})
        );
    }
}
