use heck::ToLowerCamelCase;
use quote::ToTokens;
use std::{
    fs,
    path::{Path, PathBuf},
};
use syn::{FnArg, Item, Pat, ReturnType, Type};

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=icons/icon.ico");
        println!("cargo:rerun-if-changed=native/windows.rc");
        println!("cargo:rerun-if-changed=native/windows.manifest");
        // rfd links TaskDialogIndirect, which requires Common Controls v6
        // at load time, even for test binaries that never open a dialog.
        embed_resource::compile_for_everything("native/windows.rc", embed_resource::NONE)
            .manifest_required()
            .unwrap();
    }
    println!("cargo:rerun-if-changed=src");
    let mut dispatch = NativeDispatch::new();
    generate_command_contracts(Path::new("src"), &mut dispatch);
    dispatch.write();
}

fn generate_command_contracts(directory: &Path, dispatch: &mut NativeDispatch) {
    for entry in fs::read_dir(directory).expect("source directory") {
        let path = entry.unwrap().path();
        if path.is_dir() {
            generate_command_contracts(&path, dispatch);
            continue;
        }
        if path.extension().and_then(|p| p.to_str()) != Some("rs") {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        let parsed =
            syn::parse_file(&source).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut generated=String::from("#[allow(unused_mut)]\npub(crate) fn register_ipc_contract(registry: &mut crate::ipc_contract::Registry) {\n");
        let mut count = 0;
        for item in parsed.items {
            let Item::Fn(function) = item else { continue };
            if !function.attrs.iter().any(|attr| {
                attr.path()
                    .segments
                    .last()
                    .is_some_and(|p| p.ident == "command")
            }) {
                continue;
            }

            count += 1;
            let cfg = function
                .attrs
                .iter()
                .filter(|attr| attr.path().is_ident("cfg"))
                .map(|a| a.to_token_stream().to_string())
                .collect::<Vec<_>>()
                .join("\n");
            generated.push_str(&format!(
                "{cfg}\n{{\nlet mut args = std::collections::BTreeMap::new();\n"
            ));
            for arg in &function.sig.inputs {
                let FnArg::Typed(arg) = arg else { continue };
                let Pat::Ident(name) = arg.pat.as_ref() else {
                    panic!("IPC argument must be named")
                };
                if let Type::Path(ty) = arg.ty.as_ref() {
                    if ty.path.segments.last().is_some_and(|segment| {
                        matches!(
                            segment.ident.to_string().as_str(),
                            "State" | "DesktopHost" | "NativeWindow"
                        )
                    }) {
                        continue;
                    }
                }
                generated.push_str(&format!(
                    "args.insert({:?}.to_string(), registry.ty::<{}>());\n",
                    name.ident.to_string().to_lower_camel_case(),
                    arg.ty.to_token_stream()
                ));
            }
            let output = match &function.sig.output {
                ReturnType::Default => "()".into(),
                ReturnType::Type(_, ty) => {
                    if let Type::Path(path) = ty.as_ref() {
                        let last = path.path.segments.last().unwrap();
                        if last.ident == "Result" {
                            let syn::PathArguments::AngleBracketed(args) = &last.arguments else {
                                panic!("Result needs arguments")
                            };
                            args.args.first().unwrap().to_token_stream().to_string()
                        } else {
                            ty.to_token_stream().to_string()
                        }
                    } else {
                        ty.to_token_stream().to_string()
                    }
                }
            };
            dispatch.add(&function, output == "()");
            generated.push_str(&format!("let result=registry.ty::<{output}>();\nregistry.command({:?}, args, result);\n}}\n",function.sig.ident.to_string()));
        }
        if count == 0 {
            continue;
        }
        generated.push_str("}\n");
        let name = path
            .to_string_lossy()
            .replace(['/', '\\'], "_")
            .replace(".rs", "");
        let destination =
            PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join(format!("{name}_ipc.rs"));
        fs::write(destination, generated).unwrap();
        println!("cargo:rerun-if-changed={}", path.display());
    }
}

// Compile the explicitly registered host commands into native, typed calls. Infer
// argument types from each function so no wire model is duplicated in the UI.
struct NativeDispatch {
    paths: std::collections::BTreeMap<String, String>,
    arms: std::collections::BTreeMap<String, String>,
}

impl NativeDispatch {
    fn new() -> Self {
        let mut paths = std::collections::BTreeMap::new();
        for path in include_str!("src/native_commands.txt").lines() {
            let name = path.rsplit("::").next().unwrap().to_owned();
            assert!(
                paths.insert(name, path.to_owned()).is_none(),
                "duplicate command {path}"
            );
        }
        Self {
            paths,
            arms: Default::default(),
        }
    }

    fn add(&mut self, function: &syn::ItemFn, unit: bool) {
        let name = function.sig.ident.to_string();
        let path = self
            .paths
            .remove(&name)
            .unwrap_or_else(|| panic!("unregistered command {name}"));
        let mut args = Vec::new();
        for input in &function.sig.inputs {
            let FnArg::Typed(arg) = input else {
                panic!("invalid command argument")
            };
            let Pat::Ident(id) = &*arg.pat else {
                panic!("expected a named command argument")
            };
            let ty = match &*arg.ty {
                Type::Path(p) => p.path.segments.last().unwrap().ident.to_string(),
                _ => String::new(),
            };
            args.push(match ty.as_str() {
                "State" => "app.state()".to_owned(),
                "DesktopHost" => "app.clone()".to_owned(),
                "NativeWindow" => "window.clone()".to_owned(),
                _ => format!(
                    "argument(&mut args, {:?})?",
                    id.ident.to_string().to_lower_camel_case()
                ),
            });
        }
        let asynchronous = if function.sig.asyncness.is_some() {
            ".await"
        } else {
            ""
        };
        let fallible = match &function.sig.output {
            ReturnType::Type(_, ty) if matches!(&**ty, Type::Path(p) if p.path.segments.last().is_some_and(|s| s.ident == "Result")) => {
                ".map_err(|e| e.to_string())?"
            }
            _ => "",
        };
        let call = format!("crate::{path}({}){asynchronous}{fallible}", args.join(","));
        let body = if unit {
            format!("{call}; Ok(Value::Null)")
        } else {
            format!("let output={call}; serde_json::to_value(output).map_err(|e|e.to_string())")
        };
        self.arms
            .insert(name.clone(), format!("{name:?} => {{ {body} }},"));
    }

    fn write(self) {
        assert!(
            self.paths.is_empty(),
            "missing command definitions: {:?}",
            self.paths
        );
        let arms = self.arms.into_values().collect::<Vec<_>>().join("\n");
        let code =
            format!("match command {{ {arms} _ => Err(\"unknown native command\".into()) }}");
        fs::write(
            PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("native_dispatch.rs"),
            code,
        )
        .unwrap();
    }
}
