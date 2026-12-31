use std::collections::HashMap;

use super::*;
use crate::shortcut::Chord;

/// What runs with the extension, as `id input; id input`.
fn runs(said: &str, typing: bool) -> String {
    match find(said, typing).unwrap_or_else(|| panic!("\"{said}\" is a command")).does {
        Does::Run { steps, .. } => steps.iter().map(|(id, input)| format!("{id} {input}").trim().to_string()).collect::<Vec<_>>().join("; "),
        other => format!("{other:?}"),
    }
}

#[test]
fn only_vs_code_counts() {
    for name in ["code", "Code", "Code.exe", "Code - Insiders"] {
        assert!(is_vscode(name), "{name}");
    }
    for name in ["", "chrome", "codeblocks", "cursor"] {
        assert!(!is_vscode(name), "{name}");
    }
}

#[test]
fn every_line_of_the_list_can_be_read_and_every_phrase_reaches_its_own_line() {
    let mut seen: HashMap<String, &str> = HashMap::new();
    for line in table::lines() {
        table::parse(line).unwrap_or_else(|why| panic!("{line}: {why}"));
        let (said, does) = line.split_once(" -> ").expect("checked above");
        for phrase in said.split(" / ") {
            if let Some(before) = seen.insert(phrase.to_string(), line) {
                panic!("\"{phrase}\" is listed twice:\n{before}\n{line}");
            }
            let example = phrase
                .replace("<n>", "12").replace("<m>", "20").replace("<text>", "fix it").replace("<find>", "total").replace("<words2>", "sum").replace("<words>", "total")
                .replace("<file>", "main.c").replace("<symbol>", "init").replace("<name>", "src");
            let hit = find(&example, false).unwrap_or_else(|| panic!("\"{example}\" is not understood"));
            let first = does.split(['|', ';']).next().unwrap_or("").replace("[confirm]", "").replace("[not while typing]", "").replace("[search]", "");
            if let (Does::Run { steps, .. }, Some(id)) = (&hit.does, first.split_whitespace().next()) {
                assert_eq!(steps[0].0, id, "\"{example}\" went to another line");
            }
            assert_eq!(hit.confirm, does.contains("[confirm]"), "{example}");
            if let Does::Run { keys, .. } = &hit.does {
                assert!(keys.iter().all(|k| Chord::is_valid(k)), "{keys:?}");
            }
        }
    }
}

#[test]
fn articles_leads_and_mishearings_do_not_matter() {
    for said in ["Go to Claude Code.", "To go to Claude Code.", "go to cloud code", "Open Claude Code, please.", "hey oasis, go to the clawed code",
        "Go to the cloud code chat.", "Open the Claude chat.", "Switch to the cloud code tab", "Go to Cloud Court.", "Open Cloud Core.", "Go to Cloud Co."] {
        assert_eq!(runs(said, true), "claude-vscode.focus \"keyboardOnly\"", "{said}");
    }
    assert_eq!(runs("Open a folder please.", true), "workbench.action.files.openFolder");
    assert_eq!(runs("go to codecs", true), "chatgpt.openSidebar");
    assert_eq!(runs("go to the codex chat", true), "chatgpt.openSidebar");
    // Copilot's own chat is still "the chat", and the user's own words are never changed.
    assert_eq!(runs("go to the chat", true), "workbench.action.chat.focusInput");
    assert!(find("the cloud court case", true).is_none());
}

#[test]
fn a_named_folder_is_opened_by_name() {
    for (said, name) in [("Open Oasis Win folder.", "Oasis Win"), ("open the oasis voice folder", "oasis voice"), ("Open OSS Win Folder.", "OSS Win")] {
        assert_eq!(runs(said, true), format!("oasis.openFolder {{\"name\": \"{name}\"}}"));
    }
}

#[test]
fn names_and_numbers_are_taken_as_said() {
    assert_eq!(runs("create a file called app dot py", true), r#"oasis.newItem {"kind": "file", "name": "app.py"}"#);
    assert_eq!(runs("make a new file called My underscore Notes.", true), r#"oasis.newItem {"kind": "file", "name": "My_Notes"}"#);
    assert_eq!(runs("open main dot c", true), r#"oasis.openFile {"name": "main.c"}"#);
    assert_eq!(runs("go to line forty two in main dot c", true), r#"oasis.goto {"line": 42, "file": "main.c"}"#);
    assert_eq!(runs("go to line 1,205.", true), r#"oasis.goto {"line": 1205}"#);
    assert_eq!(runs("go to line one hundred and five", true), r#"oasis.goto {"line": 105}"#);
    assert_eq!(runs("delete lines twelve to twenty", true), r#"oasis.select {"from": 12, "to": 20}; editor.action.deleteLines"#);
    assert_eq!(runs("change total to sum in line 12", true), r#"oasis.word {"line": 12, "word": "total", "with": "sum"}"#);
    assert_eq!(runs("who calls read data", true), r#"oasis.terminal {"text": "wsl cscope -dL -3 read_data"}"#);
}

#[test]
fn spoken_words_cannot_break_out_of_the_input_or_into_a_shell() {
    assert_eq!(runs(r#"tell the agent say "hi" a\b"#, true), r#"workbench.action.chat.open {"query": "say \"hi\" a\\b"}"#);
    for said in ["who calls main; rm x", "create a folder called ../secret", "create a folder called a/b", "find the text $(x)", "create a file called what:ever"] {
        assert!(find(said, true).is_none(), "{said}");
    }
    // What publishes or runs code always asks first, also as one step of several.
    for said in ["push", "save all then push", "yes run it", "run that in terminal", "run selected text in terminal"] {
        assert!(find(said, true).expect("a command").confirm, "{said}");
    }
    // Free text for a terminal always asks first.
    assert!(find("run npm run dev in the terminal", true).expect("a command").confirm);
}

#[test]
fn a_search_in_vs_code_is_a_search_in_the_file() {
    // The first three as the owner's log had them on 2026-12-31; two went to Google.
    for (said, text) in [
        ("Search for the word right.", "right"), ("Search in VS Code for the word write", "write"), ("Search and file for clipboard.", "clipboard"), ("Find and file job.", "job"), ("find in file job", "job"),
        ("search clipboard", "clipboard"), ("search for set text", "set text"), ("Search for clipboard in this file.", "clipboard"),
        ("find the word total", "total"), ("find clipboard", "clipboard"), ("search this file for main dot c", "main.c"), ("search for string", "string"),
    ] {
        assert_eq!(runs(said, true), format!("oasis.find {{\"text\": \"{text}\"}}"), "{said}");
    }
    for said in ["Search and file.", "Search in file.", "search in this file", "Search.", "find"] {
        assert_eq!(runs(said, true), "actions.find", "{said}");
    }
    assert!(runs("search all files for clipboard", true).starts_with("workbench.action.findInFiles {\"query\": \"clipboard\""));
    assert_eq!(runs("Find in the whole project.", true), "workbench.action.findInFiles");
    assert!(runs("find job in the project", true).starts_with("workbench.action.findInFiles {\"query\": \"job\""));
    assert_eq!(runs("Open job dot r s", true), r#"oasis.openFile {"name": "job.rs"}"#);
    assert_eq!(runs("Go to live twenty seven.", true), r#"oasis.goto {"line": 27}"#);
    // The web when it is named, or when it is a question; VS Code's own commands stay its own.
    for said in [
        "search google for rust lifetimes", "search for rust lifetimes on google", "google rust lifetimes", "search youtube for rust", "search for rust in chrome",
        "search the internet for rust", "search for how to fix the borrow checker error in rust", "find all references", "find references",
        "find the login bug and fix it", "find the bug in the login page",
    ] {
        assert!(find(said, true).is_none(), "{said}: {:?}", find(said, true));
    }
}

#[test]
fn several_commands_in_one_sentence_run_in_order() {
    assert_eq!(
        runs("Save everything, run the tests, and show problems.", true),
        "workbench.action.files.saveAll; testing.runAll; workbench.actions.view.problems"
    );
    assert_eq!(runs("open main dot c and go to line 40", true), r#"oasis.goto {"line": 40, "file": "main.c"}"#);
    assert_eq!(runs("save all then push", true), "workbench.action.files.saveAll; git.push");
    assert!(find("save everything and tell me a joke", true).is_none());
}

#[test]
fn talk_stays_text_while_typing() {
    for said in [
        "", "open the folder and read it", "I want to create a folder later", "create a folder called", "find where the login is handled",
        "ask the user what they want", "try again", "push the changes to master when done", "open the door", "folder called x",
        "go to claude code and ask about the tests", "reply yes and continue",
        "So when I say open Oasis win folder it is not able to recognize that it is a particular folder",
    ] {
        assert!(find(said, true).is_none(), "{said}: {:?}", find(said, true));
    }
    assert_eq!(runs("try again", false), "workbench.action.chat.retry");
}

#[test]
fn without_the_extension_the_shortcut_is_pressed_or_nothing() {
    let act = |said: &str, connected| action(&find(said, true).expect("a command"), said, connected).map(|a| (a.kind.clone(), a.value.clone(), a.steps.iter().map(|s| s.value.clone()).collect::<Vec<_>>()));
    let none: Vec<String> = Vec::new();
    assert_eq!(act("open folder", true), Some(("EditorCommand".into(), r#"[{"id":"workbench.action.files.openFolder"}]"#.into(), none.clone())));
    assert_eq!(act("open folder", false), Some(("Automation".into(), String::new(), vec!["Ctrl+K".into(), "Ctrl+O".into()])));
    assert_eq!(act("go to claude code", false), Some(("Shortcut".into(), "Alt+Y".into(), none.clone())));
    assert_eq!(act("zoom in", false), Some(("Shortcut".into(), "Ctrl+=".into(), none.clone())));
    assert_eq!(act("send it", true), Some(("Shortcut".into(), "Enter".into(), none)));
    assert_eq!(act("push", false), None);
    let (kind, _, steps) = act("find the chat about login", true).expect("an action");
    assert_eq!((kind.as_str(), steps), ("Automation", vec![r#"[{"id":"workbench.action.chat.pickAgentSession"}]"#.to_string(), "400".into(), "login".into()]));
}

/// A piece of what VS Code really lists, with the owner's extensions.
fn some_commands() -> Vec<live::Command> {
    [
        ("extension.liveServer.goOnline", "Live Server: Open with Live Server"),
        ("editor.action.formatDocument", ""),
        ("prettier.forceFormatDocument", "Format Document (Forced)"),
        ("editor.action.toggleMinimap", ""),
        ("editor.action.sortLinesAscending", ""),
        ("editor.action.sortLinesDescending", ""),
        ("workbench.action.restartExtensionHost", ""),
        ("jupyter.restartkernel", "Jupyter: Restart Kernel"),
        ("jupyter.restartkernelandrunallcells", "Jupyter: Restart Kernel and Run All Cells"),
        ("python.setInterpreter", "Python: Select Interpreter"),
        ("timeline.focus", ""),
        ("timeline.open", ""),
        ("git.deleteBranch", "Git: Delete Branch..."),
        ("git.commit.createBranch", "Create a branch from this commit"),
        ("git.openChange", "Git: Open Changes"),
        ("git.openFile", "Git: Open File"),
        ("workbench.action.showHover", ""),
    ]
    .iter()
    .map(|(id, title)| live::Command { id: (*id).into(), title: (*title).into() })
    .collect()
}

fn call(said: &str, picked: Option<(Option<usize>, f64)>) -> live::Call {
    live::judge(live::shortlist(said, &some_commands(), false), false, picked)
}

fn id_of(m: &live::Match) -> String {
    match &m.hit.does {
        Does::Run { steps, .. } => steps[0].0.clone(),
        other => format!("{other:?}"),
    }
}

#[test]
fn a_command_nobody_listed_is_found_by_its_title() {
    for (said, id) in [
        ("Open with Live Server.", "extension.liveServer.goOnline"),
        ("toggle the minimap", "editor.action.toggleMinimap"),
        ("format this document", "editor.action.formatDocument"),
        ("Please sort the lines ascending", "editor.action.sortLinesAscending"),
        ("reload the kernel", "jupyter.restartkernel"),
        ("select the python interpreter", "python.setInterpreter"),
    ] {
        match call(said, None) {
            live::Call::Run(m) => assert_eq!((id_of(&m).as_str(), m.hit.confirm), (id, false), "{said}"),
            other => panic!("{said}: {other:?}"),
        }
    }
    let live::Call::Run(m) = call("delete a branch", None) else { panic!("sure") };
    assert!(m.hit.confirm, "it loses something, so it asks");
}

#[test]
fn close_ones_are_asked_about_and_nothing_is_guessed() {
    let live::Call::Choose(some) = call("open the timeline", None) else { panic!("two are as good") };
    assert!((2..=live::CHOICES).contains(&some.len()), "{some:?}");
    for said in ["open whatsapp", "open the pod bay doors", "go to maria", "add a docstring"] {
        assert_eq!(call(said, None), live::Call::Nothing, "{said}");
    }
}

#[test]
fn the_local_model_settles_a_close_one_only_when_it_is_sure() {
    let second = id_of(&live::shortlist("open the timeline", &some_commands(), false)[1]);
    let live::Call::Run(m) = call("open the timeline", Some((Some(1), 0.95))) else { panic!("picked") };
    assert_eq!(id_of(&m), second);
    assert!(matches!(call("open the timeline", Some((Some(1), 0.4))), live::Call::Choose(_)));
    assert_eq!(call("open the timeline", Some((None, 0.95))), live::Call::Nothing);
}

#[test]
fn words_for_a_text_box_and_for_the_screen_are_left_alone() {
    for (said, typing, want) in [
        ("toggle the minimap", true, true),
        ("the minimap is too wide", true, false),
        ("create a new branch for this and commit", true, false),
        ("minimap", false, true),
        ("click format document", false, false),
        ("reply to the message", false, false),
        ("open the file that has the parser in it and show me what the bug was", false, false),
    ] {
        assert_eq!(live::command_like(said, typing), want, "{said}");
    }
    assert_eq!(live::title_of("workbench.action.files.saveAll"), "Files: Save All");
}
