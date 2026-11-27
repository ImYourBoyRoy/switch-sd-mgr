// ./src-tauri/src/core/hosts.rs
//! Atmosphere hosts-file coverage check shared by the Security Shield and SD preflight.
//! Operational Notes: Atmosphere matches entries top to bottom with `*`/`?` wildcards, so
//! `127.0.0.1 *nintendo*` covers every Nintendo host. Any matching entry (loopback block or
//! a redirect such as the documented conntest sinkhole) keeps the console off the real server.

pub fn hosts_content_status(content: &str, domains: &[String]) -> String {
    let entries: Vec<(wildmatch::WildMatch, bool)> = content
        .lines()
        .filter_map(|line| {
            let line = line.split('#').next().unwrap_or_default();
            let mut fields = line.split_whitespace();
            let address = fields.next()?.trim_matches(['[', ']']);
            let is_block = matches!(address, "0.0.0.0" | "127.0.0.1" | "::" | "::1");
            let patterns: Vec<_> = fields
                .map(|host| {
                    (
                        wildmatch::WildMatch::new(&host.trim_end_matches('.').to_ascii_lowercase()),
                        is_block,
                    )
                })
                .collect();
            (!patterns.is_empty()).then_some(patterns)
        })
        .flatten()
        .collect();

    let covered = domains
        .iter()
        .filter(|domain| {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            entries.iter().any(|(pattern, _)| pattern.matches(&domain))
        })
        .count();

    if !domains.is_empty() && covered == domains.len() {
        "blocked".to_string()
    } else {
        "inconclusive".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::hosts_content_status;

    fn domains() -> Vec<String> {
        [
            "conntest.nintendowifi.net",
            "receive-lp1.dg.srv.nintendo.net",
            "receive-lp1.erpt.srv.nintendo.net",
        ]
        .map(String::from)
        .to_vec()
    }

    #[test]
    fn wildcard_entries_cover_the_checked_nintendo_hosts() {
        let hosts = "# managed\n127.0.0.1 *nintendo*\n95.216.149.205 *conntest.nintendowifi.net\n";
        assert_eq!(hosts_content_status(hosts, &domains()), "blocked");
    }

    #[test]
    fn the_shipped_default_hosts_file_passes_its_own_check() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../../../configs/hosts_config.json")).unwrap();
        for id in ["hosts_default", "hosts_emummc"] {
            let content = config[id]["overrides"]["content"].as_str().unwrap();
            assert_eq!(hosts_content_status(content, &domains()), "blocked", "{id}");
        }
    }

    #[test]
    fn partial_or_unrelated_entries_are_inconclusive() {
        let partial = "127.0.0.1 conntest.nintendowifi.net\n";
        assert_eq!(hosts_content_status(partial, &domains()), "inconclusive");
        assert_eq!(hosts_content_status("", &domains()), "inconclusive");
        assert_eq!(
            hosts_content_status("127.0.0.1 ads.example.com\n", &domains()),
            "inconclusive"
        );
    }
}
