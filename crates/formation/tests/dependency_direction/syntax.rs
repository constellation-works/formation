//! Collect paths first so even forward references see the bindings of their own scope.

use proc_macro2::{TokenStream, TokenTree};
use std::collections::HashMap;
use syn::ext::IdentExt;
use syn::parse::discouraged::Speculative;
use syn::parse::{ParseStream, Parser};
use syn::spanned::Spanned;
use syn::visit::{self, Visit};
use syn::{Block, ExprPath, ItemExternCrate, ItemMod, ItemUse, Path, Token, UseTree, Visibility};

struct Scope {
    module: String,
    // Only blocks inherit unqualified names. Modules reach parents through super.
    enclosing: Option<usize>,
    imports: HashMap<String, Vec<String>>,
}

struct Reference {
    file: String,
    line: usize,
    scope: usize,
    path: String,
    export: Option<String>,
}

#[derive(Default)]
pub(super) struct Graph {
    modules: HashMap<String, usize>,
    scopes: Vec<Scope>,
    references: Vec<Reference>,
}

impl Graph {
    pub(super) fn violations(&self) -> Vec<String> {
        let mut failures = Vec::new();
        for reference in &self.references {
            let paths = self.resolve_all(reference.scope, &reference.path, Vec::new());
            if let Some(reason) = paths.iter().find_map(|path| {
                super::violation(
                    &reference.file,
                    &reference.path,
                    path,
                    reference.export.as_deref(),
                )
            }) {
                failures.push(format!(
                    "{}:{}: {reason}: {}",
                    reference.file, reference.line, reference.path
                ));
            }
        }
        failures
    }

    fn bindings(&self, mut scope: usize, name: &str) -> Option<(usize, Vec<String>)> {
        loop {
            if let Some(targets) = self.scopes[scope].imports.get(name) {
                return Some((scope, targets.clone()));
            }
            scope = self.scopes[scope].enclosing?;
        }
    }

    fn resolve_all(&self, scope: usize, path: &str, seen: Vec<(usize, String)>) -> Vec<String> {
        if let Some(absolute) = path.strip_prefix("::") {
            let _ = seen;
            return vec![absolute.into()];
        }
        let mut module = self.scopes[scope].module.as_str();
        let mut parts = path.split("::").peekable();
        let mut base = None;
        if parts.next_if_eq(&"crate").is_some() {
            base = Some("crate");
        } else if parts.next_if_eq(&"self").is_some() {
            base = Some(module);
        }
        while parts.next_if_eq(&"super").is_some() {
            let Some((parent, _)) = module.rsplit_once("::") else {
                return vec![path.into()];
            };
            module = parent;
            base = Some(module);
        }
        let Some(name) = parts.next() else {
            return vec![base.unwrap_or(path).into()];
        };
        let owner = match base {
            Some(prefix) => self.modules.get(prefix).copied(),
            None => Some(scope),
        };
        let mut targets =
            if let Some((owner, imported)) = owner.and_then(|owner| self.bindings(owner, name)) {
                let key = (owner, name.to_owned());
                if seen.contains(&key) {
                    return vec![path.into()];
                }
                let mut targets = Vec::new();
                for target in imported {
                    let mut branch = seen.clone();
                    branch.push(key.clone());
                    targets.extend(self.resolve_all(owner, &target, branch));
                }
                targets
            } else if let Some(prefix) = base {
                let local = format!("{prefix}::{name}");
                if path.starts_with("super::")
                    && !self.modules.contains_key(&local)
                    && super::short_parent_import(&self.scopes[scope].module, name)
                {
                    vec![format!("crate::app::{name}")]
                } else {
                    vec![local]
                }
            } else if name == "app" {
                vec!["crate::app".into()]
            } else {
                vec![name.into()]
            };
        for part in parts {
            targets = self.expand_intermediate(targets, part, path, &seen);
        }
        dedup(targets)
    }

    fn expand_intermediate(
        &self,
        targets: Vec<String>,
        part: &str,
        path: &str,
        seen: &[(usize, String)],
    ) -> Vec<String> {
        let mut expanded = Vec::new();
        for target in targets {
            if self.modules.contains_key(&format!("{target}::{part}")) {
                expanded.push(format!("{target}::{part}"));
                continue;
            }
            let Some(module) = self.modules.get(&target).copied() else {
                expanded.push(format!("{target}::{part}"));
                continue;
            };
            let Some((owner, imported)) = self.bindings(module, part) else {
                expanded.push(format!("{target}::{part}"));
                continue;
            };
            let key = (owner, part.to_owned());
            for imported in imported {
                if imported.trim_start_matches("::") == format!("{target}::{part}") {
                    expanded.push(format!("{target}::{part}"));
                    continue;
                }
                if seen.contains(&key) {
                    expanded.push(path.into());
                    continue;
                }
                let mut branch = seen.to_vec();
                branch.push(key.clone());
                expanded.extend(self.resolve_all(owner, &imported, branch));
            }
        }
        expanded
    }

    pub(super) fn add(&mut self, file: &str, source: &str) -> syn::Result<()> {
        let tree = syn::parse_file(source)?;
        let (_, relative) = file.split_once("/src/").unwrap_or_default();
        let mut module = String::from("crate");
        if !matches!(relative, "main.rs" | "lib.rs") {
            for part in relative.trim_end_matches(".rs").split('/') {
                if part != "mod" {
                    module.push_str("::");
                    module.push_str(part);
                }
            }
        }
        let scope = self.module(module);
        Collector {
            graph: self,
            file,
            scope,
        }
        .visit_file(&tree);
        Ok(())
    }

    fn insert_binding(&mut self, scope: usize, name: String, target: String) {
        let targets = self.scopes[scope].imports.entry(name).or_default();
        if !targets.contains(&target) {
            targets.push(target);
        }
    }

    fn module(&mut self, name: String) -> usize {
        if let Some(id) = self.modules.get(&name) {
            return *id;
        }
        let id = self.scope(name.clone(), None);
        self.modules.insert(name, id);
        id
    }

    fn local_module(&mut self, name: String) -> usize {
        let id = self.scope(name.clone(), None);
        self.modules.insert(name, id);
        id
    }

    fn scope(&mut self, module: String, enclosing: Option<usize>) -> usize {
        let id = self.scopes.len();
        self.scopes.push(Scope {
            module,
            enclosing,
            imports: HashMap::new(),
        });
        id
    }
}

struct Collector<'graph> {
    graph: &'graph mut Graph,
    file: &'graph str,
    scope: usize,
}

impl Collector<'_> {
    fn record(
        &mut self,
        path: String,
        line: usize,
        alias: Option<String>,
        vis: Option<&Visibility>,
    ) {
        let export =
            matches!(vis, Some(Visibility::Public(_))).then(|| alias.clone().unwrap_or_default());
        if let Some(name) = alias.filter(|name| name != "_") {
            self.graph.insert_binding(self.scope, name, path.clone());
        }
        self.graph.references.push(Reference {
            file: self.file.into(),
            line,
            scope: self.scope,
            path,
            export,
        });
    }

    fn import(&mut self, prefix: &str, tree: &UseTree, vis: &Visibility) {
        let (name, alias) = match tree {
            UseTree::Path(path) => {
                self.import(
                    &format!("{prefix}{}::", path.ident.unraw()),
                    &path.tree,
                    vis,
                );
                return;
            }
            UseTree::Group(group) => {
                for item in &group.items {
                    self.import(prefix, item, vis);
                }
                return;
            }
            UseTree::Glob(_) => {
                self.record(
                    format!("{prefix}*"),
                    tree.span().start().line,
                    None,
                    Some(vis),
                );
                return;
            }
            UseTree::Name(item) => (&item.ident, None),
            UseTree::Rename(item) => (&item.ident, Some(&item.rename)),
        };
        let path = if name == "self" && !prefix.is_empty() {
            prefix.trim_end_matches("::").into()
        } else {
            format!("{prefix}{}", name.unraw())
        };
        let binding = alias.map_or_else(
            || path.rsplit("::").next().unwrap_or_default().into(),
            |ident| ident.unraw().to_string(),
        );
        self.record(path, name.span().start().line, Some(binding), Some(vis));
    }

    fn enter_block(&mut self) {
        let module = self.graph.scopes[self.scope].module.clone();
        self.scope = self.graph.scope(module, Some(self.scope));
    }

    // Macro languages can mix arbitrary punctuation with Rust. Ask syn for each
    // Rust fragment and descend into remaining groups without interpreting literals.
    fn fragments(&mut self, input: ParseStream<'_>) -> syn::Result<()> {
        while !input.is_empty() {
            let fork = input.fork();
            if (input.peek(Token![use]) || input.peek(Token![pub]))
                && let Ok(item) = fork.parse::<ItemUse>()
            {
                self.visit_item_use(&item);
                input.advance_to(&fork);
                continue;
            }
            let fork = input.fork();
            if input.peek(Token![mod])
                && let Ok(item) = fork.parse::<ItemMod>()
            {
                self.visit_item_mod(&item);
                input.advance_to(&fork);
                continue;
            }
            let fork = input.fork();
            if (input.peek(Token![extern]) || input.peek(Token![pub]))
                && let Ok(item) = fork.parse::<ItemExternCrate>()
            {
                self.visit_item_extern_crate(&item);
                input.advance_to(&fork);
                continue;
            }
            let fork = input.fork();
            if let Ok(path) = fork.parse::<ExprPath>() {
                self.visit_expr_path(&path);
                input.advance_to(&fork);
            } else if let TokenTree::Group(group) = input.parse()? {
                self.visit_token_stream(&group.stream());
            }
        }
        Ok(())
    }
}

impl<'ast> Visit<'ast> for Collector<'_> {
    fn visit_block(&mut self, block: &'ast Block) {
        let parent = self.scope;
        self.enter_block();
        visit::visit_block(self, block);
        self.scope = parent;
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        let parent = self.scope;
        let name = item.ident.unraw().to_string();
        // A module inside a block is local to that block, so a same-named
        // module in a sibling block must not share its scope.
        let block_local = self.graph.scopes[parent].enclosing.is_some();
        let module = if block_local {
            format!(
                "{}::{name}#{}",
                self.graph.scopes[parent].module,
                self.graph.scopes.len()
            )
        } else {
            format!("{}::{name}", self.graph.scopes[parent].module)
        };
        self.graph
            .insert_binding(parent, name, format!("::{module}"));
        self.scope = if block_local {
            self.graph.local_module(module)
        } else {
            self.graph.module(module)
        };
        visit::visit_item_mod(self, item);
        self.scope = parent;
    }

    fn visit_item_extern_crate(&mut self, item: &'ast ItemExternCrate) {
        let name = item.rename.as_ref().map_or(&item.ident, |(_, alias)| alias);
        self.record(
            format!("::{}", item.ident.unraw()),
            item.ident.span().start().line,
            Some(name.unraw().to_string()),
            Some(&item.vis),
        );
    }

    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        let prefix = if item.leading_colon.is_some() {
            "::"
        } else {
            ""
        };
        self.import(prefix, &item.tree, &item.vis);
        visit::visit_item_use(self, item);
    }

    fn visit_path(&mut self, path: &'ast Path) {
        if path.segments.len() > 1 {
            let mut parts = Vec::new();
            if path.leading_colon.is_some() {
                parts.push(String::new());
            }
            for segment in &path.segments {
                parts.push(segment.ident.unraw().to_string());
            }
            self.record(parts.join("::"), path.span().start().line, None, None);
        }
        visit::visit_path(self, path);
    }

    fn visit_token_stream(&mut self, tokens: &'ast TokenStream) {
        let parent = self.scope;
        self.enter_block();
        let parse = |input: ParseStream<'_>| self.fragments(input);
        parse
            .parse2(tokens.clone())
            .unwrap_or_else(|error| panic!("{}: {error}", self.file));
        self.scope = parent;
    }
}

fn dedup(targets: Vec<String>) -> Vec<String> {
    let mut unique = Vec::new();
    for target in targets {
        if !unique.contains(&target) {
            unique.push(target);
        }
    }
    unique
}
