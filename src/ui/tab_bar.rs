pub(crate) fn compact_tab_title(raw: &str) -> &str {
    let title = raw.trim();
    if title.is_empty() {
        return "shell";
    }

    let is_path = |value: &str| {
        value == "~" || value == "/" || value.starts_with("~/") || value.starts_with('/')
    };
    let extracted = match title.split_once(':') {
        Some((prefix, suffix))
            if prefix.contains('@')
                && !prefix.chars().any(char::is_whitespace)
                && (suffix.starts_with('~') || suffix.starts_with('/')) =>
        {
            Some(suffix)
        }
        _ if is_path(title) => Some(title),
        _ => None,
    };
    let Some(path) = extracted else {
        return title;
    };
    if !is_path(path) {
        return title;
    }

    let without_trailing = path.trim_end_matches('/');
    let path = if without_trailing.is_empty() {
        "/"
    } else {
        without_trailing
    };
    if path == "~" || path == "/" {
        return path;
    }
    path.rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::compact_tab_title;

    #[test]
    fn compact_tab_title_shortens_paths_and_preserves_process_titles() {
        assert_eq!(
            compact_tab_title(
                "rafaelporto@Mac-Pro-de-Rafael:~/Documents/Developer/Desktop/kern-terminal"
            ),
            "kern-terminal"
        );
        assert_eq!(compact_tab_title("user@host:~"), "~");
        assert_eq!(compact_tab_title("user@host:/"), "/");
        assert_eq!(compact_tab_title("~/a/b/"), "b");
        assert_eq!(compact_tab_title("/usr/local/bin"), "bin");
        assert_eq!(compact_tab_title("pi"), "pi");
        assert_eq!(compact_tab_title("nvim src/main.rs"), "nvim src/main.rs");
        assert_eq!(compact_tab_title("cargo test"), "cargo test");
        assert_eq!(compact_tab_title(""), "shell");
        assert_eq!(compact_tab_title("   "), "shell");
    }
}
