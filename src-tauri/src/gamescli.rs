// ./src-tauri/src/gamescli.rs
//! The command line face of the game manager: `switch-sd-mgr games <tool> ...` and `self-update`.
//! Operational Notes: the `games` commands are GENERATED from the MCP tool list (`core::mcp::all_tools`),
//! so every capability exists on the command line with the same name, the same arguments and the same JSON
//! as the MCP server, and (through `core::api`) as the desktop app's `cmd_games_*` commands; a tool cannot
//! be added to one face and forgotten in another. Output rules: the JSON result goes to standard output,
//! progress and the one-line summary to standard error; errors are the three-part plain message (what
//! happened, what is still safe, what to do), as text on standard error or, with `--json`, as an
//! `{ "error": { ... } }` object on standard output. Exit codes: 0 done, 1 a problem was found or the
//! command could not do it, 2 wrong arguments.
use clap::{Arg, ArgAction, ArgMatches, Command, builder::PossibleValuesParser};
use serde_json::{Map, Value, json};
use std::io::IsTerminal;
use switch_sd_mgr_lib::core::api::{self, ApiError, ErrorCode, Progress, ProgressEvent};
use switch_sd_mgr_lib::core::mcp::{self, McpOptions, McpServer, Tool};
use switch_sd_mgr_lib::core::selfupdate;

/// `flag-name` for a `snake_case` argument.
fn kebab(name: &str) -> String {
    name.replace('_', "-")
}

/// A believable value for an example line.
fn example_value(key: &str) -> &'static str {
    match key {
        "image" | "source" | "card" => "card:SWITCHTEST",
        "title_id" => "0100000000001000",
        "confirm" => "<plan_hash, delta_id or title id from the previous step>",
        "to" => "sd",
        "path" | "package" | "delta_out" | "out_dir" | "export_dir" | "firmware_dir"
        | "undo_file" | "config" => "<path>",
        "hardware" => "mariko",
        "choice" => "keep-on-console",
        "kind" => "nro",
        "action" => "add",
        _ => "<value>",
    }
}

/// The one-line description: the tool's title.
fn about(tool: &Tool) -> String {
    tool.title.to_string()
}

fn long_about(tool: &Tool) -> String {
    let props = tool.schema["properties"].as_object();
    let required: Vec<&str> = tool.schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let shown_name = if tool.name == "games_check" {
        "check".to_string()
    } else {
        kebab(tool.name)
    };
    let mut example = format!("switch-sd-mgr games {shown_name}");
    for key in &required {
        let kind = props.and_then(|p| p.get(*key)).map(|d| d["type"].clone());
        match kind.as_ref().and_then(Value::as_str) {
            Some("boolean") => example.push_str(&format!(" --{}", kebab(key))),
            Some("array") if *key == "items" => {
                example.push_str(&format!(" --title {}", example_value("title_id")));
            }
            _ if tool.name.starts_with("storage_") && *key == "item" => {
                example.push_str(" --item downloads");
            }
            _ if (tool.name == "emummc_restore" || tool.name.starts_with("emummc_backup_"))
                && *key == "image" =>
            {
                example.push_str(" --image <path>");
            }
            _ => example.push_str(&format!(" --{} {}", kebab(key), example_value(key))),
        }
    }
    let has_confirm = props.is_some_and(|p| p.contains_key("confirm"));
    format!(
        "{}\n\nChanges something: {}.\n\nExample:\n  {example}\n\nThe JSON result goes to standard output (the same JSON as the MCP tool `{}` and the app's command), progress and a one-line summary to standard error. Exit codes: 0 done, 1 a problem was found or it could not be done, 2 wrong arguments.",
        tool.description,
        if tool.write && has_confirm {
            "yes (it says what in the description; the step needs --confirm from the plan or the previous step)"
        } else if tool.write {
            "yes (it says what in the description)"
        } else {
            "no, read-only"
        },
        tool.name
    )
}

/// The `games` command with one subcommand per tool.
pub fn command() -> Command {
    let mut games = Command::new("games")
        .bin_name("switch-sd-mgr games")
        .about("Manage the games on a Switch memory card: plan, build, apply, finish (same as the MCP tools)")
        .long_about(
            "Manage the games on a Switch emuMMC and its memory card. Every command here has the same name, arguments and JSON as the MCP server's tool and the app's command. Changes always go plan, build, apply, finish: a plan is read-only and returns a plan_hash, a build needs that hash as --confirm and writes a delta file (never the card), applying the delta needs its delta_id as --confirm, and the finish steps tidy the memory card afterwards. Cards are named card:LABEL (for example card:SWITCHTEST); the main card (SWITCH SD) is refused by every write.",
        )
        .subcommand_required(true)
        .arg_required_else_help(true)
        .arg(
            Arg::new("json")
                .long("json")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Print errors as JSON on standard output too"),
        );
    for (order, tool) in mcp::all_tools().iter().enumerate() {
        games = games.subcommand(tool_command(tool).display_order(order));
    }
    games
}

fn tool_command(tool: &Tool) -> Command {
    let mut command = Command::new(kebab(tool.name))
        .about(about(tool))
        .long_about(long_about(tool));
    // The short spelling people type: `games check` is the games check (the tool is `games_check`).
    if tool.name == "games_check" {
        command = command.visible_alias("check");
    }
    let required: Vec<&str> = tool.schema["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let mut has_items = false;
    if let Some(props) = tool.schema["properties"].as_object() {
        for (key, def) in props {
            let description = def["description"].as_str().unwrap_or("").to_string();
            let mut arg = Arg::new(key.clone()).long(kebab(key));
            let is_required = required.contains(&key.as_str());
            arg = match def["type"].as_str() {
                Some("boolean") => arg.action(ArgAction::SetTrue).help(description),
                Some("integer") => arg
                    .value_parser(clap::value_parser!(u64))
                    .value_name("NUMBER")
                    .help(description),
                Some("array") if def["items"]["type"] == "string" => arg
                    .action(ArgAction::Append)
                    .value_name(key.to_ascii_uppercase())
                    .help(format!("{description} (repeat the flag for several)")),
                Some("array") | Some("object") => {
                    if key == "items" {
                        has_items = true;
                    }
                    arg.value_name("JSON")
                        .help(format!("{description} (give it as JSON)"))
                }
                _ => match def["enum"].as_array() {
                    Some(values) => arg
                        .value_parser(PossibleValuesParser::new(
                            values.iter().filter_map(Value::as_str).map(str::to_string),
                        ))
                        .help(description),
                    None => arg.value_name(key.to_ascii_uppercase()).help(description),
                },
            };
            // The same argument under the name people already know from other tools: `--force` approves the replacement the MCP tools call
            // `overwrite`, and `--plan-only` is the dry run.
            arg = match key.as_str() {
                "overwrite" => arg.visible_alias("force"),
                "dry_run" => arg.visible_alias("plan-only"),
                // `games check --game ID` is the short way to name one game (the argument is `only`; `--only` is its name everywhere).
                "only" if tool.name == "games_check" => arg.visible_alias("game"),
                _ => arg,
            };
            if is_required && key != "items" && def["type"] != "boolean" {
                arg = arg.required(true);
            }
            command = command.arg(arg);
        }
    }
    if has_items {
        command = command
            .arg(
                Arg::new("title")
                    .long("title")
                    .value_name("TITLE_ID")
                    .action(ArgAction::Append)
                    .help(
                        "A game (16 hex digits) to remove; repeat for several. Instead of --items",
                    ),
            )
            .arg(
                Arg::new("no_cascade")
                    .long("no-cascade")
                    .action(ArgAction::SetTrue)
                    .help("With --title: remove only that title, not its update and add-ons"),
            );
    }
    command
}

/// The arguments of one call as the tool's JSON object.
fn args_of(tool: &Tool, matches: &ArgMatches) -> Result<Value, ApiError> {
    let mut args = Map::new();
    if let Some(props) = tool.schema["properties"].as_object() {
        for (key, def) in props {
            match def["type"].as_str() {
                Some("boolean") => {
                    if matches.get_flag(key) {
                        args.insert(key.clone(), json!(true));
                    }
                }
                Some("integer") => {
                    if let Some(n) = matches.get_one::<u64>(key) {
                        args.insert(key.clone(), json!(n));
                    }
                }
                Some("array") if def["items"]["type"] == "string" => {
                    if let Some(list) = matches.get_many::<String>(key) {
                        args.insert(key.clone(), json!(list.collect::<Vec<_>>()));
                    }
                }
                Some("array") | Some("object") => {
                    if let Some(text) = matches.get_one::<String>(key) {
                        let value: Value = serde_json::from_str(text).map_err(|e| {
                            ApiError::invalid(format!("--{} is not valid JSON: {e}", kebab(key)))
                        })?;
                        args.insert(key.clone(), value);
                    }
                }
                _ => {
                    if let Some(text) = matches.get_one::<String>(key) {
                        args.insert(key.clone(), json!(text));
                    }
                }
            }
        }
    }
    if tool.schema["properties"]["items"].is_object()
        && let Some(titles) = matches.get_many::<String>("title")
    {
        let cascade = !matches.get_flag("no_cascade");
        args.insert(
            "items".into(),
            json!(
                titles
                    .map(|t| json!({ "title_id": t, "cascade": cascade }))
                    .collect::<Vec<_>>()
            ),
        );
    }
    Ok(Value::Object(args))
}

/// Progress lines on standard error.
pub struct StderrProgress;

impl Progress for StderrProgress {
    fn report(&self, event: &ProgressEvent) {
        // The games check reports many times a second: one line per game, with the percentage of the bytes read so far.
        if event.operation == "games_check" {
            static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());
            let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
            if *last == event.message {
                return;
            }
            last.clone_from(&event.message);
            if let (Some(done), Some(total)) = (event.done, event.total)
                && total > 0
            {
                eprintln!("[games_check] {}% - {}", done * 100 / total, event.message);
                return;
            }
        }
        eprintln!("[{}] {}: {}", event.operation, event.stage, event.message);
    }
}

/// The exit code of an error: wrong arguments are 2, everything else 1.
pub fn exit_code_of(error: &ApiError) -> i32 {
    if error.code == ErrorCode::InvalidArgument {
        2
    } else {
        1
    }
}

/// Prints an error as the three plain parts (text on standard error) or as JSON (standard output).
pub fn print_error(error: &ApiError, json_mode: bool) {
    if json_mode {
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({ "error": error.to_plain_json() }))
                .unwrap_or_default()
        );
        return;
    }
    let plain = error.plain();
    eprintln!("What happened: {}", plain.what_happened);
    eprintln!("What is still safe: {}", plain.still_safe);
    eprintln!("What to do: {}", plain.what_to_do);
}

/// True when the result says the thing that was asked about has a problem (exit code 1 though the
/// command itself worked): a plan that cannot be carried out, a health check that found a problem,
/// a delta that does not fit the card.
pub fn problem_in(tool: &str, data: &Value) -> bool {
    match tool {
        "install_plan" => data["installable"] == json!(false),
        "uninstall_plan" | "uninstall_bulk_plan" => {
            data["executable"] == json!(false)
                || data["plan"]["refusals"]
                    .as_array()
                    .is_some_and(|r| !r.is_empty())
        }
        "move_plan" => data["plan"]["refusals"]
            .as_array()
            .is_some_and(|r| !r.is_empty()),
        "card_health" | "games_check" => data["overall"] == json!("problem"),
        // Something on a card is wrong (a finding with severity `problem`); things that are only missing or out of date
        // are the normal answer of a look, not a failure.
        "care_status" => data["cards"].as_array().is_some_and(|cards| {
            cards.iter().any(|card| {
                card["issues"]
                    .as_array()
                    .is_some_and(|issues| issues.iter().any(|i| i["severity"] == json!("problem")))
            })
        }),
        // A plan with a destination and a layout that cannot be carried out (it does not fit, or something
        // is refused). Looking at a card without choosing a destination is not a problem.
        "clone_plan" => {
            data["destination"]["kind"] != json!("none") && data["executable"] == json!(false)
        }
        "delta_verify" => {
            data["ready_to_apply"] == json!(false) && data["already_applied"] != json!(true)
        }
        "library_scan" => data["failed"].as_u64().unwrap_or(0) > 0,
        // A preview that found a folder it may not empty without approval is not a failure of the command, but it is not done either.
        "firmware_place" => data["outcome"] == json!("needs_approval"),
        // A plan that has something it cannot do (a refusal); "nothing to change" is a normal answer.
        "care_plan" => data["refusals"].as_array().is_some_and(|r| !r.is_empty()),
        // A card that does not show what the update wrote.
        "care_verify" => data["verify"]["mismatches"]
            .as_array()
            .is_some_and(|m| !m.is_empty()),
        _ => false,
    }
}

/// Runs `switch-sd-mgr games ...`. `args` are the words after `games`. Returns the exit code.
pub fn run(args: &[String], json_mode: bool) -> i32 {
    let command = command();
    let matches = match command
        .try_get_matches_from(std::iter::once("games".to_string()).chain(args.iter().cloned()))
    {
        Ok(matches) => matches,
        // Help and version exit 0, a usage error exits 2.
        Err(error) => error.exit(),
    };
    let json_mode = json_mode || matches.get_flag("json");
    let Some((name, sub)) = matches.subcommand() else {
        return 2;
    };
    let tools = mcp::all_tools();
    let Some(tool) = tools.iter().find(|t| kebab(t.name) == name) else {
        return 2;
    };
    let result = args_of(tool, sub).and_then(|call| {
        // The person typing the command owns the files: any path is allowed, and writing tools are
        // available because the command itself is the intent. Every safety gate (the main card, the
        // confirm values, the plan hashes) lives in core::api and applies exactly as for the MCP server.
        let server = McpServer::new(McpOptions {
            allow_write: true,
            roots: Vec::new(),
            main_label: api::MAIN_CARD_LABEL.to_string(),
            default_keys: None,
            any_path: true,
        });
        server.call_direct(tool.name, &call, &StderrProgress)
    });
    match result {
        Ok((text, data)) => {
            if !json_mode && !text.is_empty() {
                eprintln!("{text}");
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&data).unwrap_or_else(|_| "{}".into())
            );
            i32::from(problem_in(tool.name, &data))
        }
        Err(error) => {
            print_error(&error, json_mode);
            exit_code_of(&error)
        }
    }
}

/// `switch-sd-mgr self-update [--check] [--yes]`. `--check` only looks (read-only); without it the
/// newer version is shown, confirmed (`--yes` or a typed yes) and installed. Never starts what it
/// downloaded and never installs without the confirmation.
pub fn self_update(check_only: bool, yes: bool, json_mode: bool) -> i32 {
    let info = match selfupdate::app_update_check() {
        Ok(info) => info,
        Err(error) => {
            print_error(&error, json_mode);
            return exit_code_of(&error);
        }
    };
    if check_only {
        if json_mode {
            println!(
                "{}",
                serde_json::to_string_pretty(&info).unwrap_or_default()
            );
        } else if info.newer {
            println!(
                "Version {} is available (this is {}).",
                info.latest, info.current
            );
            if let Some(notes) = &info.notes {
                println!("\n{notes}\n");
            }
            if info.install.can_update_itself {
                println!("Install it with: switch-sd-mgr self-update");
            } else {
                println!(
                    "This copy cannot update itself: {}. {}",
                    info.install.reason.as_deref().unwrap_or(""),
                    info.install.what_to_do.as_deref().unwrap_or("")
                );
            }
        } else {
            println!("{} is the newest version.", info.current);
        }
        return 0;
    }
    if !info.newer {
        if json_mode {
            println!(
                "{}",
                json!({ "updated": false, "from": info.current, "to": info.current })
            );
        } else {
            println!("{} is the newest version: nothing to do.", info.current);
        }
        return 0;
    }
    if !json_mode {
        println!(
            "Update {} -> {} ({}).",
            info.current,
            info.latest,
            info.asset
                .as_deref()
                .unwrap_or("no download for this computer")
        );
        if let Some(notes) = &info.notes {
            println!("\n{notes}\n");
        }
    }
    if !yes {
        if !std::io::stdin().is_terminal() {
            let error = ApiError::invalid("self-update needs a yes: run it again with --yes");
            print_error(&error, json_mode);
            return 2;
        }
        eprint!("Install version {} now? [y/N] ", info.latest);
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        if !matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
            println!("Nothing was changed.");
            return 0;
        }
    }
    match selfupdate::app_update_apply(&info.latest, &StderrProgress) {
        Ok(result) => {
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&result).unwrap_or_default()
                );
            } else {
                println!(
                    "Updated to {}. Start the program again to use it. The old program is kept beside it until the next start.",
                    result.to
                );
                println!("{}", result.verify_hint);
            }
            0
        }
        Err(error) => {
            print_error(&error, json_mode);
            exit_code_of(&error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_a_games_command_with_help_an_example_and_exit_codes() {
        let games = command();
        let tools = mcp::all_tools();
        let names: Vec<&str> = games.get_subcommands().map(Command::get_name).collect();
        assert_eq!(names.len(), tools.len(), "one command per tool");
        for tool in &tools {
            let sub = games
                .find_subcommand(kebab(tool.name))
                .unwrap_or_else(|| panic!("`games {}` is missing", kebab(tool.name)));
            let about = sub.get_about().map(|a| a.to_string()).unwrap_or_default();
            assert!(
                !about.trim().is_empty(),
                "{}: needs a one-line about",
                tool.name
            );
            assert!(
                !about.contains('\n'),
                "{}: the about is one line",
                tool.name
            );
            let long = sub
                .get_long_about()
                .map(|a| a.to_string())
                .unwrap_or_default();
            assert!(long.contains("Example:"), "{}: needs an example", tool.name);
            assert!(long.contains("Exit codes: 0 done, 1 "), "{}", tool.name);
            assert!(long.contains("Changes something:"), "{}", tool.name);
            assert_eq!(
                long.contains("Changes something: yes"),
                tool.write,
                "{}: the write note must match the tool's write flag",
                tool.name
            );
            for arg in sub.get_arguments() {
                assert!(
                    arg.get_help().is_some() || arg.get_id() == "help",
                    "{}: --{} has no help",
                    tool.name,
                    arg.get_id()
                );
            }
            // Flag names are the tool's argument names with dashes, never invented ones.
            if let Some(props) = tool.schema["properties"].as_object() {
                for key in props.keys() {
                    assert!(
                        sub.get_arguments()
                            .any(|a| a.get_long() == Some(kebab(key).as_str())),
                        "{}: --{} is missing",
                        tool.name,
                        kebab(key)
                    );
                }
            }
        }
    }

    #[test]
    fn the_target_flags_are_named_the_same_in_every_command_that_takes_a_card() {
        let games = command();
        for tool in mcp::all_tools() {
            // A full card target: image plus keys, base offset and SD root (a delta check only names the card).
            if tool.schema["properties"]["image"].is_object()
                && tool.schema["properties"]["base_offset"].is_object()
            {
                let sub = games.find_subcommand(kebab(tool.name)).unwrap();
                for flag in ["image", "keys", "base-offset", "sd-root"] {
                    assert!(
                        sub.get_arguments().any(|a| a.get_long() == Some(flag)),
                        "{}: --{flag} is missing",
                        tool.name
                    );
                }
                let image = sub
                    .get_arguments()
                    .find(|a| a.get_long() == Some("image"))
                    .unwrap();
                assert!(
                    image.is_required_set(),
                    "{}: --image is required",
                    tool.name
                );
            }
        }
    }

    #[test]
    fn arguments_become_the_tools_json_and_usage_errors_are_caught() {
        let games = command();
        let matches = games
            .clone()
            .try_get_matches_from([
                "games",
                "uninstall-bulk-plan",
                "--image",
                "card:SWITCHTEST",
                "--title",
                "0100000000001000",
                "--title",
                "0100000000002000",
                "--no-cascade",
                "--export-first",
                "--export-dir",
                "/tmp/x",
            ])
            .unwrap();
        let (name, sub) = matches.subcommand().unwrap();
        let tools = mcp::all_tools();
        let tool = tools.iter().find(|t| kebab(t.name) == name).unwrap();
        let args = args_of(tool, sub).unwrap();
        assert_eq!(args["image"], "card:SWITCHTEST");
        assert_eq!(args["export_first"], true);
        assert_eq!(
            args["items"],
            json!([
                {"title_id": "0100000000001000", "cascade": false},
                {"title_id": "0100000000002000", "cascade": false}
            ])
        );
        // The same arguments the MCP server would validate.
        assert!(mcp::validate_args(&tool.schema, &args).is_ok());

        // A missing required flag, an unknown value and an unknown command are usage errors.
        for bad in [
            vec![
                "games",
                "move-plan",
                "--image",
                "card:X",
                "--title-id",
                "01",
            ],
            vec![
                "games",
                "move-plan",
                "--image",
                "card:X",
                "--title-id",
                "01",
                "--to",
                "moon",
            ],
            vec!["games", "no-such-command"],
        ] {
            let error = games.clone().try_get_matches_from(bad).unwrap_err();
            assert_eq!(error.exit_code(), 2);
        }
    }

    #[test]
    fn exit_codes_and_the_three_part_error() {
        assert_eq!(exit_code_of(&ApiError::invalid("x")), 2);
        assert_eq!(exit_code_of(&ApiError::refused("x")), 1);
        assert_eq!(exit_code_of(&ApiError::new(ErrorCode::Io, "x")), 1);
        // A plan that cannot be carried out, or a health problem, is exit 1 with the JSON still printed.
        assert!(problem_in("install_plan", &json!({"installable": false})));
        assert!(!problem_in("install_plan", &json!({"installable": true})));
        assert!(problem_in("card_health", &json!({"overall": "problem"})));
        assert!(!problem_in(
            "card_health",
            &json!({"overall": "needs_attention"})
        ));
        assert!(problem_in(
            "uninstall_bulk_plan",
            &json!({"executable": false})
        ));
        assert!(!problem_in("cards", &json!({})));
    }

    #[test]
    fn games_check_is_typed_as_check_with_game_flags_and_a_damaged_game_is_exit_1() {
        let matches = command()
            .try_get_matches_from([
                "games",
                "check",
                "--image",
                "card:SWITCHTEST",
                "--game",
                "0100000000001000",
                "--game",
                "0100000000002000",
            ])
            .unwrap();
        let (name, sub) = matches.subcommand().unwrap();
        assert_eq!(name, "games-check", "the alias runs the one tool");
        let tools = mcp::all_tools();
        let tool = tools.iter().find(|t| t.name == "games_check").unwrap();
        let args = args_of(tool, sub).unwrap();
        assert_eq!(
            args["only"],
            json!(["0100000000001000", "0100000000002000"])
        );
        assert_eq!(args["image"], json!("card:SWITCHTEST"));
        assert!(problem_in("games_check", &json!({"overall": "problem"})));
        assert!(!problem_in("games_check", &json!({"overall": "good"})));
        assert!(!problem_in(
            "games_check",
            &json!({"overall": "not_checked"})
        ));
        assert!(long_about(tool).contains("  switch-sd-mgr games check --image card:SWITCHTEST"));
    }

    #[test]
    fn force_and_plan_only_are_the_overwrite_and_dry_run_of_firmware_place() {
        let games = command();
        let matches = games
            .try_get_matches_from([
                "games",
                "firmware-place",
                "--card",
                "card:SWITCHTEST",
                "--force",
                "--plan-only",
            ])
            .unwrap();
        let (_, sub) = matches.subcommand().unwrap();
        let tools = mcp::all_tools();
        let tool = tools.iter().find(|t| t.name == "firmware_place").unwrap();
        let args = args_of(tool, sub).unwrap();
        assert_eq!(args["overwrite"], json!(true));
        assert_eq!(args["dry_run"], json!(true));
        assert_eq!(args["card"], json!("card:SWITCHTEST"));
        // A preview that needs the person's approval is not "done": the exit code says so.
        assert!(problem_in(
            "firmware_place",
            &json!({"outcome": "needs_approval"})
        ));
        assert!(!problem_in("firmware_place", &json!({"outcome": "placed"})));
    }
}
