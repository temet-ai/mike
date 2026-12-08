use anyhow::{Result, anyhow};
use proc_macro2::{Delimiter, TokenStream, TokenTree};
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprCall, ExprLit, Ident, ImplItem, ImplItemFn, Item, ItemConst, ItemFn,
    ItemMod, ItemStatic, Lit, LitStr, Macro, TraitItem, TraitItemFn,
};

use crate::attrs;
use crate::walk::{clean_join, file_stem, parent_dir};

const ITEM_LEVEL: &str = "(item level)";

#[derive(Debug)]
pub(crate) struct Found {
    pub(crate) func: String,
    pub(crate) text: String,
}

#[derive(Debug)]
pub(crate) struct ChildMod {
    pub(crate) files: Vec<String>,
    pub(crate) dir: Option<String>,
    pub(crate) test: bool,
}

#[derive(Debug, Default)]
pub(crate) struct FileScan {
    pub(crate) path: String,
    pub(crate) whole_file_test: bool,
    pub(crate) literals: Vec<Found>,
    pub(crate) host_reads: Vec<Found>,
    pub(crate) sql_refs: Vec<Found>,
    pub(crate) children: Vec<ChildMod>,
}

pub(crate) fn scan_source(path: &str, src: &str) -> Result<FileScan> {
    let file = syn::parse_file(src).map_err(|error| anyhow!("{path}: cannot parse: {error}"))?;
    let mut scanner = Scanner {
        scan: FileScan {
            path: path.to_owned(),
            ..FileScan::default()
        },
        scope: Vec::new(),
        inline: Vec::new(),
    };
    if attrs::is_test_only(&file.attrs) {
        scanner.scan.whole_file_test = true;
        return Ok(scanner.scan);
    }
    scanner.visit_file(&file);
    Ok(scanner.scan)
}

struct Scanner {
    scan: FileScan,
    scope: Vec<String>,
    inline: Vec<String>,
}

impl Scanner {
    fn func(&self) -> String {
        self.scope
            .last()
            .cloned()
            .unwrap_or_else(|| ITEM_LEVEL.to_owned())
    }

    fn found(&self, text: String) -> Found {
        Found {
            func: self.func(),
            text,
        }
    }

    fn on_string(&mut self, text: String) {
        if text == "HOSTNAME" {
            let read = self.found("the HOSTNAME environment variable".to_owned());
            self.scan.host_reads.push(read);
        }
        if text.contains("/proc/sys/kernel/hostname") {
            let read = self.found("/proc/sys/kernel/hostname".to_owned());
            self.scan.host_reads.push(read);
        }
        let literal = self.found(text);
        self.scan.literals.push(literal);
    }

    fn on_ident(&mut self, ident: &Ident) {
        if ident == "gethostname" {
            let read = self.found("gethostname".to_owned());
            self.scan.host_reads.push(read);
        }
    }

    fn on_hostname_command(&mut self) {
        let read = self.found("Command::new(\"hostname\")".to_owned());
        self.scan.host_reads.push(read);
    }

    fn scoped(&mut self, name: String, walk: impl FnOnce(&mut Self)) {
        self.scope.push(name);
        walk(self);
        self.scope.pop();
    }

    fn module_dir(&self) -> String {
        let path = &self.scan.path;
        let parent = parent_dir(path);
        let stem = file_stem(path);
        let mut dir = if matches!(stem, "mod" | "lib" | "main") {
            parent.to_owned()
        } else {
            format!("{parent}/{stem}")
        };
        for name in &self.inline {
            dir = format!("{dir}/{name}");
        }
        dir
    }

    fn record_child(&mut self, item: &ItemMod) {
        let test = attrs::is_test_only(&item.attrs);
        let name = item.ident.to_string();
        let name = name.trim_start_matches("r#");
        let base = self.module_dir();
        let child = match attrs::path_attr(&item.attrs) {
            Some(explicit) => {
                let anchor = if self.inline.is_empty() {
                    parent_dir(&self.scan.path).to_owned()
                } else {
                    base
                };
                ChildMod {
                    files: vec![clean_join(&anchor, &explicit)],
                    dir: None,
                    test,
                }
            }
            None => ChildMod {
                files: vec![format!("{base}/{name}.rs"), format!("{base}/{name}/mod.rs")],
                dir: Some(format!("{base}/{name}")),
                test,
            },
        };
        self.scan.children.push(child);
    }

    fn record_sql_refs(&mut self, tokens: TokenStream) {
        let crate_root = crate_root(&self.scan.path);
        for tree in tokens {
            let TokenTree::Literal(literal) = tree else {
                continue;
            };
            if let Lit::Str(s) = Lit::new(literal) {
                let value = s.value();
                if value.ends_with(".sql") {
                    let found = self.found(clean_join(&crate_root, &value));
                    self.scan.sql_refs.push(found);
                }
            }
        }
    }

    fn walk_tokens(&mut self, tokens: TokenStream) {
        let trees: Vec<TokenTree> = tokens.into_iter().collect();
        for (index, tree) in trees.iter().enumerate() {
            match tree {
                TokenTree::Group(group) => self.walk_tokens(group.stream()),
                TokenTree::Ident(ident) => {
                    self.on_ident(ident);
                    if tokens_call_hostname(&trees, index) {
                        self.on_hostname_command();
                    }
                }
                TokenTree::Literal(literal) => {
                    if let Lit::Str(s) = Lit::new(literal.clone()) {
                        self.on_string(s.value());
                    }
                }
                TokenTree::Punct(_) => {}
            }
        }
    }
}

fn crate_root(path: &str) -> String {
    path.split('/').take(2).collect::<Vec<_>>().join("/")
}

fn tokens_call_hostname(trees: &[TokenTree], index: usize) -> bool {
    let is_new = matches!(&trees[index], TokenTree::Ident(i) if i == "new");
    let after_command =
        index >= 3 && matches!(&trees[index - 3], TokenTree::Ident(i) if i == "Command");
    let Some(TokenTree::Group(args)) = trees.get(index + 1) else {
        return false;
    };
    let first = args.stream().into_iter().next();
    let names_hostname =
        matches!(first, Some(TokenTree::Literal(l)) if l.to_string() == "\"hostname\"");
    is_new && after_command && args.delimiter() == Delimiter::Parenthesis && names_hostname
}

fn calls_hostname_command(call: &ExprCall) -> bool {
    let Expr::Path(func) = call.func.as_ref() else {
        return false;
    };
    let names: Vec<String> = func
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    let is_command_new = names.ends_with(&["Command".to_owned(), "new".to_owned()]);
    let first_is_hostname = matches!(
        call.args.first(),
        Some(Expr::Lit(ExprLit { lit: Lit::Str(s), .. })) if s.value() == "hostname"
    );
    is_command_new && first_is_hostname
}

impl<'ast> Visit<'ast> for Scanner {
    fn visit_attribute(&mut self, _attr: &'ast Attribute) {}

    fn visit_item(&mut self, item: &'ast Item) {
        if let Item::Mod(module) = item
            && module.content.is_none()
        {
            self.record_child(module);
            return;
        }
        if !attrs::is_test_only(attrs::item_attrs(item)) {
            visit::visit_item(self, item);
        }
    }

    fn visit_impl_item(&mut self, item: &'ast ImplItem) {
        if !attrs::is_test_only(attrs::impl_item_attrs(item)) {
            visit::visit_impl_item(self, item);
        }
    }

    fn visit_trait_item(&mut self, item: &'ast TraitItem) {
        if !attrs::is_test_only(attrs::trait_item_attrs(item)) {
            visit::visit_trait_item(self, item);
        }
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        self.inline.push(item.ident.to_string());
        visit::visit_item_mod(self, item);
        self.inline.pop();
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        self.scoped(item.sig.ident.to_string(), |s| {
            visit::visit_item_fn(s, item)
        });
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        self.scoped(item.sig.ident.to_string(), |s| {
            visit::visit_impl_item_fn(s, item)
        });
    }

    fn visit_trait_item_fn(&mut self, item: &'ast TraitItemFn) {
        self.scoped(item.sig.ident.to_string(), |s| {
            visit::visit_trait_item_fn(s, item)
        });
    }

    fn visit_item_const(&mut self, item: &'ast ItemConst) {
        self.scoped(item.ident.to_string(), |s| visit::visit_item_const(s, item));
    }

    fn visit_item_static(&mut self, item: &'ast ItemStatic) {
        self.scoped(item.ident.to_string(), |s| {
            visit::visit_item_static(s, item)
        });
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if calls_hostname_command(call) {
            self.on_hostname_command();
        }
        visit::visit_expr_call(self, call);
    }

    fn visit_lit_str(&mut self, lit: &'ast LitStr) {
        self.on_string(lit.value());
    }

    fn visit_ident(&mut self, ident: &'ast Ident) {
        self.on_ident(ident);
    }

    fn visit_macro(&mut self, mac: &'ast Macro) {
        visit::visit_macro(self, mac);
        let reads_file = mac
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident.to_string().starts_with("query_file"));
        if reads_file {
            self.record_sql_refs(mac.tokens.clone());
        } else {
            self.walk_tokens(mac.tokens.clone());
        }
    }
}
