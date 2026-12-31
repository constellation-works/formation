//! Exercise the same parser, scope resolution and policies as the workspace check.

use super::syntax::Graph;
use super::{CLI, CORE, KIT, NETWORK, SQLITE, STORE};

fn check(file: &str, source: &str, expected: &str) {
    let mut graph = Graph::default();
    graph
        .add(file, source)
        .unwrap_or_else(|error| panic!("{file}: {source}: {error}"));
    let failures = graph.violations();
    if expected.is_empty() {
        assert!(failures.is_empty(), "{file}: {source}: {failures:?}");
    } else {
        assert!(
            failures.iter().any(|failure| {
                failure.starts_with(&format!("{file}:")) && failure.contains(expected)
            }),
            "{file}: {source}: expected {expected}, got {failures:?}"
        );
    }
}

#[test]
fn grouped_std_net() {
    for (name, source) in [
        ("lib.rs", "use std::{fmt, net};\n"),
        ("glob.rs", "use std::{net::{*}};\n"),
        (
            "block_comment.rs",
            "use std::{/* ok */ net::TcpListener};\n",
        ),
        (
            "multiline_block_comment.rs",
            "use std::{\n    /* multi\n       line */ net::TcpListener\n};\n",
        ),
    ] {
        check(&format!("{CORE}{name}"), source, NETWORK);
    }
}

#[test]
fn grant_to_mail() {
    for (name, source) in [
        ("direct.rs", "use crate::app::mail::read_only;\n"),
        ("grouped.rs", "use crate::app::{mail::SeatStatus};\n"),
        ("nested.rs", "use crate::{app::{mail::SeatStatus}};\n"),
        (
            "multiline.rs",
            "pub(crate) use crate::{\n    app::{\n        duty, mail as post,\n    },\n};\n",
        ),
        ("relative.rs", "use super::{super::{mail::{self}}};\n"),
        ("grouped_glob.rs", "use crate::app::{mail::{*}};\n"),
        ("nested_glob.rs", "use crate::{app::{mail::{*}}};\n"),
        ("relative_glob.rs", "use super::{mail::{*}};\n"),
        ("block_comment.rs", "use crate::app::{/* note */ mail};\n"),
        (
            "nested_block_comment.rs",
            "use crate::{/* note */ app::{mail}};\n",
        ),
        (
            "multiline_block_comment.rs",
            "use crate::app::{\n    /* multi\n       line */\n    mail\n};\n",
        ),
        (
            "nested_block_comment_in_comment.rs",
            "use crate::app::{/* outer /* inner */ still */ mail};\n",
        ),
        (
            "line_comment_in_block_comment.rs",
            "use crate::app::{/* // */ mail};\n",
        ),
        (
            "block_comment_before_glob.rs",
            "use crate::app::{mail::{/* note */ *}};\n",
        ),
        (
            "after_string_comment_marker.rs",
            "const S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_raw_string_comment_marker.rs",
            "const S: &str = r#\"/*\"#;\nuse crate::app::{mail};\n",
        ),
        (
            "after_char_quote.rs",
            "const C: char = '\"';\nconst S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_escaped_char_quote_block_marker.rs",
            "const C: char = '\\\"';\nconst S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_escaped_byte_quote_block_marker.rs",
            "const B: u8 = b'\\\"';\nconst S: &str = \"/*\";\nuse crate::app::{mail};\n",
        ),
        (
            "after_escaped_char_quote_slashes.rs",
            "const C: char = '\\\"';\nconst URL: &str = \"https://example.com\"; use crate::app::{mail};\n",
        ),
        (
            "after_escaped_byte_quote_slashes.rs",
            "const B: u8 = b'\\\"';\nconst URL: &str = \"https://example.com\"; use crate::app::{mail};\n",
        ),
        (
            "after_escaped_char_quote_block_comment.rs",
            "const C: char = '\\\"';\nuse crate::app::{/* note */ mail};\n",
        ),
        (
            "after_escaped_byte_quote_block_comment.rs",
            "const B: u8 = b'\\\"';\nuse crate::app::{/* note */ mail};\n",
        ),
    ] {
        check(
            &format!("{CORE}app/grant/{name}"),
            source,
            "grant must not import mail",
        );
    }
}

#[test]
fn grant_runtime_legacy_refusal() {
    for (name, source) in [
        ("plain.rs", "use crate::runtime::legacy_read_only;\n"),
        // Neither a longer module name nor a rename to `mail` is the mail app.
        (
            "nested.rs",
            "use crate::{\n    app::mail_log,\n    runtime::{legacy_read_only as mail},\n};\n",
        ),
        (
            "glob_and_comment.rs",
            "use crate::{\n    /* note */\n    runtime::{*},\n};\n\
             /* use crate::app::{mail}; */\n\
             use crate::runtime::{legacy_read_only /* as mail */};\n",
        ),
        (
            "escaped_char_quote_allowed.rs",
            "const C: char = '\\\"';\nconst S: &str = \"/*\";\nuse crate::runtime::{legacy_read_only};\n",
        ),
        (
            "escaped_byte_quote_allowed.rs",
            "const B: u8 = b'\\\"';\nconst URL: &str = \"https://example.com\"; use crate::runtime::{legacy_read_only};\n",
        ),
        (
            "escaped_char_quote_import_text.rs",
            "const C: char = '\\\"';\nconst S: &str = \"use crate::app::{mail};\";\n",
        ),
    ] {
        check(&format!("{CORE}app/grant/{name}"), source, "");
    }
}

#[test]
fn duty_file_imports() {
    let file = &format!("{CORE}app/duty/file.rs");
    for source in [
        "use crate::app::roster::catalog;",
        "use crate::app::{artifact, roster};",
        "use super::roster::catalog;",
        "use super::{artifact, roster};",
        "use super::super::roster::catalog;",
        "use super::super::{artifact, roster};",
        "use super::super::{roster::catalog};",
    ] {
        check(file, source, "duty must not import roster");
    }
    for source in [
        "use crate::app::artifact;",
        "use formation_store::contract::roster::Rank;",
    ] {
        check(file, source, "");
    }
}

#[test]
fn roster_close_imports() {
    let file = &format!("{CORE}app/roster/close.rs");
    for source in [
        "use crate::app::mail;",
        "use crate::app::{artifact, mail};",
        "use super::super::mail;",
        "use super::super::{artifact, mail};",
        "use crate::app;\nuse app::mail;",
        "use crate::app;\nuse app::{mail};",
        "use crate::app;\npub(crate) use app::{\n    artifact,\n    mail,\n};",
        "use crate::app;\nuse self::app::{mail};",
        "use crate::app as apps;\nuse apps::mail;",
        "use crate::{app as apps};\nuse apps::{mail};",
        "use crate::app::{self as apps};\nuse apps::{mail};",
        "use crate::app::{artifact::{self}, self as apps};\nuse apps::mail;",
        "use crate::app::{artifact::{self}, self as apps};\nuse apps::{mail};",
        "use crate::app as a;\nuse a as b;\nuse b::mail;",
        "use crate::app as a;\nuse a::{self as b};\nuse b::{mail};",
        "use b::{mail};\nuse a as b;\nuse crate::app as a;",
        "use crate::app as a; use a as b; use b::mail;",
        "use crate::app as a; use a::{self as b}; use b::{mail};",
        "mod nested { use crate::app as a; use a as b; use b::{mail}; }",
        "use crate::app as apps; mod child { use super::apps::mail; }",
        "use crate::app as apps;\nconst DELIMITER: char = '}';\nuse apps::mail;",
        "use crate::app as apps;\nconst DELIMITER: u8 = b'}';\nuse apps::mail;",
        "mod child {\n\tuse crate::app as apps;\n    use apps::mail;\n}",
        "mod child {\n    use crate::app as apps;\n\tuse apps::mail;\n}",
        "use crate::app as a; fn example() { a::mail::send(); }",
        "use crate::app as mail; fn example() { let _ = mail::mail::ID; mail::mail::send(); }",
        "const EXAMPLE: u8 = 0; use crate::app::{mail};",
        "const EXAMPLE: &str = \"{ use x; }\"; use crate::app::{mail};",
        "const QUOTE: char = '\"'; use crate::app::{mail};",
        "const QUOTE: char = '\\\"'; const EXAMPLE: &str = \";\"; use crate::app::{mail};",
    ] {
        check(file, source, "roster must not import mail");
    }
    for source in [
        "const EXAMPLE: &str = \"Example: { use crate::app::{mail}; }\";",
        "const EXAMPLE: &str = r#\"Example: { use crate::app::{mail}; }\"#;",
        "const EXAMPLE: &str = \"Example: {\n    use crate::app::{mail};\n}\";",
        "const QUOTE: char = '\\\"'; const EXAMPLE: &str = \"Example: { use crate::app::{mail}; }\";",
        "use formation_store::contract::{audit, message};",
        "use formation_store::contract;\nuse contract::{message as mail};",
        "use crate::app;\nuse app::{artifact};",
        "use crate::app as apps;\nuse apps::{artifact};",
        "use crate::app::{artifact::{self as other}, self as apps};\nuse other::{mail};",
        "use formation_store::contract as a;\nuse a as b;\nuse b::{audit, message as mail};",
        "use crate::app as a; use a as b; use b::{artifact};",
        "use crate::app as apps; mod child { mod apps { pub mod mail {} } use self::apps::mail; }",
        "use crate::app as apps;\nconst DELIMITER: char = '}';\nuse apps::artifact;",
        "use crate::app as apps;\nconst DELIMITER: u8 = b'}';\nuse apps::artifact;",
        "mod child {\n\tuse crate::app as apps;\n    use apps::artifact;\n}",
        "use crate::app as mail; fn example() { let _ = mail::artifact::ID; }",
        "mod first { use crate::app as a; } mod second { use super::local::message as a; use a as b; use b::mail; }",
        "use crate::app as a; mod nested { use super::local::a; use a as b; use b::mail; }",
        "mod first { use crate::app as a; } mod second { use super::local::message as a; use a::{self as b}; use b::{mail}; }",
    ] {
        check(file, source, "");
    }
    for source in [
        "use crate::app::grant;",
        "use super::super::{artifact, grant as permissions};",
        "use crate::{app as a}; use a::{grant::EffectiveSeat as Seat};",
        "use super::super as a; use a::{grant};",
        "use crate::app as a; use a as b; use b::grant;",
        "mod child {\n\tuse crate::app as a;\n    fn example() { a::grant::read(); }\n}",
    ] {
        check(file, source, "roster must not import grant");
    }
    check(
        file,
        "use crate::app as a; mod nested { use super::local::a; use a::grant; }",
        "",
    );
    for source in [
        "fn example() { crate::app::grant::read(); }",
        "use crate::app as a; fn example() { self::a :: grant::read(); }",
    ] {
        check(file, source, "roster must not import grant");
    }
    for source in [
        "use crate::app as a;\n    mod nested { use super::local::a; fn example() { a::grant::read(); } }\n    mod child { mod a { pub mod grant { pub fn read() {} } } fn example() { a::grant::read(); } }",
        "use formation_store::contract::{grant as local};",
    ] {
        check(file, source, "");
    }
    check(
        file,
        "use crate::app::{seat_view as view};",
        "roster must not import seat_view",
    );
}

#[test]
fn grant_mod_imports() {
    let file = &format!("{CORE}app/grant/mod.rs");
    check(
        file,
        "use crate::app as a; use a::{hook::hidden};",
        "grant must not import hook",
    );
    check(
        file,
        "use crate::app::roster::{catalog, keeper}; use crate::runtime::hidden;",
        "",
    );
}

#[test]
fn update_mod_imports() {
    let file = &format!("{CORE}app/update/mod.rs");
    check(
        file,
        "use super::{hook::hidden};",
        "update must not import hook",
    );
    check(
        file,
        "use super::init::HookProvider; use crate::runtime::hidden;",
        "",
    );
}

#[test]
fn platoon_plan_imports() {
    let file = &format!("{CORE}app/platoon/plan.rs");
    check(
        file,
        "use crate::app::{rank as command};",
        "platoon must not import rank",
    );
    check(
        file,
        "use crate::app::{roster as command};",
        "platoon must not import roster",
    );
    check(
        file,
        "use crate::app::{unit as command};",
        "platoon must not import unit",
    );
    check(
        file,
        "use crate::app::{group as command};",
        "platoon must not import group",
    );
    for source in [
        "use super::super::{roster::Command};",
        "use crate::app as a; fn example() { a::roster::exec(); }",
    ] {
        check(file, source, "platoon must not import roster");
    }
    check(
        file,
        "use crate::{runtime::Ctx};",
        "rules are pure functions over record shapes",
    );
    check(
        file,
        "use super::catalog; use formation_store::contract::roster::Rank;",
        "",
    );
}

#[test]
fn roster_mod_imports() {
    let file = &format!("{CORE}app/roster/mod.rs");
    check(
        file,
        "use super::super::app::{mail};",
        "roster must not import mail",
    );
    check(
        file,
        "pub use crate::app::platoon::plan::{decode_plan, validate_plan};",
        "",
    );
    check(
        file,
        "fn example() { crate::app::\n    grant::read(); }",
        "roster must not import grant",
    );
    check(file, "fn example() { crate::app\n    ::rank::read(); }", "");
    for source in [
        "mod child {\n\tuse super::super::grant::TOKEN;\n}",
        "mod child\n{ fn example() {\n\tsuper::super::super::app::grant::read();\n} }",
    ] {
        check(file, source, "roster must not import grant");
    }
    for source in [
        "mod grant { pub const TOKEN: u8 = 0; }\n    mod child { use super::grant::TOKEN; }",
        "mod app { pub mod grant { pub const TOKEN: u8 = 0; } }\n    mod child { use super::app::grant::TOKEN; }",
    ] {
        check(file, source, "");
    }
}

#[test]
fn paired_subjects_across_rust_syntax() {
    let file = &format!("{CORE}app/roster/mod.rs");
    for template in [
        "use crate::app::SUBJECT;",
        "use crate::app::{artifact, SUBJECT as other};",
        "use crate::{app::{SUBJECT::{self as other}}};",
        "use crate::app::SUBJECT::*;",
        "use crate::app as first; use first as second; use second::SUBJECT;",
        "mod child { use super::super::SUBJECT; }",
        "use crate::app as apps; mod child { use super::apps::SUBJECT; }",
        "fn sample() { crate::app\n ::SUBJECT::read(); }",
        "mod child {\n\tuse crate::app as apps;\n\tuse apps::SUBJECT;\n}",
        "fn sample() { log!(key => [crate::app::SUBJECT::read()]); }",
        "use crate::app as apps; fn sample() { assert!(apps::SUBJECT::COUNT < 2); }",
        "wrap! { use crate::app as apps; use apps::{SUBJECT}; }",
        "use crate::app as apps; fn sample() { let _ = '}'; apps::SUBJECT::read(); }",
        "use crate::app as apps; fn sample() { other::apps(); apps::SUBJECT::read(); }",
        "use crate::r#app::r#SUBJECT;",
    ] {
        check(
            file,
            &template.replace("SUBJECT", "grant"),
            "roster must not import grant",
        );
        check(file, &template.replace("SUBJECT", "rank"), "");
    }
}

#[test]
fn lookalikes_and_local_names() {
    let file = &format!("{CORE}app/roster/mod.rs");
    for source in [
        r#"const TEXT: &str = "use crate::app::mail;";"#,
        r##"show!(r#"use crate::app::mail;"#, '}', '\'');"##,
        "// use crate::app::mail;",
        "/* outer /* use crate::app::mail; */ still */",
        "mod app { pub mod mail {} } use app::mail;",
        "mod mail {} mod child { use super::mail; }",
        "use crate::app as alias; fn sample() { mod alias {} use alias::grant; }",
        "use crate::app as alias; fn sample() { other::alias(); }",
        "use std::{env, fs}; fn sample() { env::var(\"X\"); fs::read(\"y\"); }",
    ] {
        check(file, source, "");
    }
}

#[test]
fn aliases_cross_files_only_through_module_paths() -> syn::Result<()> {
    let mut graph = Graph::default();
    graph.add(
        &format!("{CORE}app/roster/close.rs"),
        "use super::local::message as a; use a as b; use b::mail;",
    )?;
    graph.add(
        &format!("{CORE}app/roster/scope_fixture.rs"),
        "use crate::app as a;",
    )?;
    assert!(graph.violations().is_empty());
    graph.add(
        &format!("{CORE}app/roster/scope_fixture/child.rs"),
        "use super::a as apps; use apps::mail;",
    )?;
    let failures = graph.violations();
    assert_eq!(failures.len(), 1, "{failures:?}");
    assert!(failures[0].contains("child.rs:1: roster must not import mail"));
    Ok(())
}

#[test]
fn module_boundaries() {
    for (root, file, source, message) in [
        (STORE, "lib.rs", "use ::std::net::TcpStream;", NETWORK),
        (CORE, "lib.rs", "use std as lib; use lib::net;", NETWORK),
        (
            CORE,
            "lib.rs",
            "use formation_store::{repository::HomeRead};",
            "formation_store::repository",
        ),
        (
            CORE,
            "runtime/mod.rs",
            "use crate::{app::mail};",
            "runtime must not import",
        ),
        (CORE, "runtime/mod.rs", "use crate::composition;", ""),
        (
            CORE,
            "app/mail/rule.rs",
            "use crate::{composition::Env};",
            "rules are pure",
        ),
        (
            CORE,
            "app/mail/rules/check.rs",
            "use crate::runtime;",
            "rules are pure",
        ),
        (
            CORE,
            "app/mail/mod.rs",
            "fn run() { Runtime::start(); }",
            "runtime::exec",
        ),
        (
            CLI,
            "output/mod.rs",
            "use crate::{cli::Cli};",
            "output must not import",
        ),
        (
            CLI,
            "output/mod.rs",
            "fn show() { crate::command::dispatch(); }",
            "output must not import",
        ),
        (CLI, "output/mod.rs", "use crate::output::common;", ""),
        (
            STORE,
            "contract/card.rs",
            "use crate::{driver::sqlite};",
            "contracts must not",
        ),
        (
            CORE,
            "app/roster/mod.rs",
            "use crate::app::unit::UnitAddition;",
            "roster must not import unit",
        ),
        (
            CORE,
            "app/grant/guard.rs",
            "use crate::app::unit::UnitAddition;",
            "grant must not import unit",
        ),
        (
            CORE,
            "app/mail/join.rs",
            "use crate::app::unit::UnitAddition;",
            "mail must not import unit",
        ),
        (
            CORE,
            "app/unit/mod.rs",
            "use crate::app::roster::GroupStatus;",
            "",
        ),
        (
            CORE,
            "app/unit/mod.rs",
            "use crate::app::group::GroupListing;",
            "unit must not import group",
        ),
        (
            CORE,
            "app/group/staffing.rs",
            "use crate::app::unit::UnitAddition;",
            "",
        ),
        (
            CORE,
            "app/roster/mod.rs",
            "use crate::app::group::GroupListing;",
            "roster must not import group",
        ),
        (
            CORE,
            "app/grant/guard.rs",
            "use crate::app::group::GroupListing;",
            "grant must not import group",
        ),
        (
            CORE,
            "app/request/carry.rs",
            "use crate::app::group::GroupListing;",
            "request must not import group",
        ),
        (
            CORE,
            "app/group/read.rs",
            "use crate::app::roster::GroupStatus;",
            "",
        ),
        (
            CORE,
            "app/group/read.rs",
            "use crate::app::status::Overview;",
            "group must not import status",
        ),
        (
            CORE,
            "app/status/group.rs",
            "use crate::app::group::duty_gaps;",
            "",
        ),
        (
            STORE,
            "contract/audit.rs",
            "use cw_fs::File;",
            "contracts must not",
        ),
        (STORE, "contract/mod.rs", "use crate::contract::card;", ""),
    ] {
        check(&format!("{root}{file}"), source, message);
    }
    let repository = &format!("{STORE}repository/card.rs");
    check(
        repository,
        &format!("extern crate {SQLITE};"),
        "kit re-export",
    );
    check(repository, &format!("use {SQLITE}::Row;"), "kit re-export");
    let via_kit = format!("use {KIT}::{SQLITE}::Row;");
    check(repository, &via_kit, "");
    check(repository, &format!("pub {via_kit}"), "must not re-export");
    check(repository, &format!("pub(crate) {via_kit}"), "");
    check(
        repository,
        "pub use driver::{Db as Handle};",
        "must not re-export",
    );
    check(
        &format!("{STORE}contract/card.rs"),
        &via_kit,
        "contracts must not",
    );
}

#[test]
fn intermediate_aliases() {
    let file = &format!("{CORE}x.rs");
    check(
        file,
        "mod m { pub(super) use std as s; } type T = m::s::net::TcpStream;",
        NETWORK,
    );
    check(
        file,
        "mod m { pub(super) use std as s; } type T = m::s::fmt::Error;",
        "",
    );
    check(
        file,
        "mod m { pub(super) use super::m as s; } type T = m::s::net::TcpStream;",
        "",
    );
    let roster = &format!("{CORE}app/roster/mod.rs");
    check(
        roster,
        "mod m { pub(super) use crate::app as a; } type T = m::a::grant::Token;",
        "roster must not import grant",
    );
    check(
        roster,
        "mod m { pub(super) use crate::app as a; } type T = m::a::rank::Token;",
        "",
    );
    let repository = &format!("{STORE}repository/card.rs");
    check(
        repository,
        &format!("mod m {{ pub(super) use {SQLITE} as s; }} type T = m::s::Row;"),
        "kit re-export",
    );
    check(
        repository,
        &format!("mod m {{ pub(super) use {KIT}::{SQLITE} as s; }} type T = m::s::Row;"),
        "",
    );
    check(
        repository,
        &format!("mod m {{ pub(super) use {KIT} as k; }} pub use m::k::{SQLITE}::Row;"),
        "must not re-export",
    );
}

#[test]
fn shared_name_bindings() {
    let file = &format!("{CORE}x.rs");
    for source in [
        "use std as s; use core::mem::drop as s; type T = s::net::TcpStream;",
        "use core::mem::drop as s; use std as s; type T = s::net::TcpStream;",
    ] {
        check(file, source, NETWORK);
    }
    for source in [
        "use std as s; use core::mem::drop as s; type T = s::fmt::Error;",
        "use core::mem::drop as s; use std as s; type T = s::fmt::Error;",
    ] {
        check(file, source, "");
    }
}

#[test]
fn block_local_modules_are_isolated() {
    let file = &format!("{CORE}app/roster/close.rs");
    let local = concat!(
        "fn first() { mod helper { pub mod catalog {",
        " pub mod mail { pub fn unread() {} } }",
        " pub fn call() { catalog::mail::unread(); } } }",
    );
    let aliasing = "fn second() { mod helper { use crate::app as catalog; } }";
    for source in [
        format!("{local}\n{aliasing}"),
        format!("{aliasing}\n{local}"),
    ] {
        check(file, &source, "");
    }
    check(
        file,
        concat!(
            "fn actor() { mod helper { use crate::app as catalog;",
            " pub fn call() { catalog::mail::unread(); } } }",
        ),
        "roster must not import mail",
    );
}

#[test]
fn macro_extern_crate() {
    let repository = &format!("{STORE}repository/card.rs");
    check(
        repository,
        &format!("emit!(extern crate {SQLITE};);"),
        "kit re-export",
    );
    check(
        repository,
        &format!("emit!(extern crate {SQLITE} as db;);"),
        "kit re-export",
    );
    check(repository, "emit!(extern crate std;);", "");
    check(repository, "emit!(extern crate std as standard;);", "");
}
