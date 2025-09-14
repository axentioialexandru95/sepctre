use zed_extension_api as zed;

struct Spectre;

impl zed::Extension for Spectre {
    fn new() -> Self { Self }

    fn language_servers(&mut self, _workspace: &zed::Workspace) -> zed::Result<Vec<zed::LanguageServer>> {
        // Start Spectre as a workspace-wide LSP on stdio.
        let server = zed::LanguageServer {
            name: "spectre".into(),
            // Associate with common web languages; Spectre publishes diagnostics by file URI
            // and will work regardless, but Zed currently requires a language association.
            languages: vec![
                "JavaScript".into(),
                "TypeScript".into(),
                "TypeScript React".into(),
                "JavaScript React".into(),
                "JSON".into(),
                "TSX".into(),
                "JSX".into(),
            ],
            command: zed::Command {
                command: "spectre".into(),
                args: vec![],
                env: vec![
                    ("SPECTRE_HOST".into(), "127.0.0.1".into()),
                    ("SPECTRE_PORT".into(), "8123".into()),
                ],
            },
            initialization_options: None,
            ..Default::default()
        };
        Ok(vec![server])
    }

    fn commands(&mut self) -> zed::Result<Vec<zed::CommandDefinition>> {
        Ok(vec![
            zed::CommandDefinition::new("Spectre: Clear All", "spectre.clearAll"),
            zed::CommandDefinition::new("Spectre: Clear Current File", "spectre.clearFile"),
            zed::CommandDefinition::new("Spectre: Enable for Next.js (dev)", "spectre.enableNextjs"),
            zed::CommandDefinition::new("Spectre: Disable for Next.js (dev)", "spectre.disableNextjs"),
        ])
    }

    fn handle_command(&mut self, command: &str, ctx: &mut zed::CommandContext) -> zed::Result<()> {
        match command {
            "spectre.clearAll" => {
                ctx.request_workspace_execute_command("spectre", "spectre.clearAll", vec![])?;
            }
            "spectre.clearFile" => {
                if let Some(path) = ctx.active_file_path() {
                    let uri = zed::uri::from_path(&path);
                    ctx.request_workspace_execute_command("spectre", "spectre.clearFile", vec![serde_json::json!(uri)])?;
                }
            }
            "spectre.enableNextjs" => {
                ctx.request_workspace_execute_command("spectre", "spectre.enableNextjs", vec![])?;
            }
            "spectre.disableNextjs" => {
                ctx.request_workspace_execute_command("spectre", "spectre.disableNextjs", vec![])?;
            }
            _ => {}
        }
        Ok(())
    }

    fn on_workspace_open(&mut self, ctx: &mut zed::CommandContext) -> zed::Result<()> {
        // Best-effort: automatically enable Next.js dev wiring once.
        // If spectre isn't up yet, this request will be ignored silently.
        let _ = ctx.request_workspace_execute_command("spectre", "spectre.enableNextjs", vec![]);
        Ok(())
    }
}

zed::register_extension!(Spectre);
