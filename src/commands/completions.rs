use crate::cli::Cli;
use crate::error::Result;
use clap::CommandFactory;
use clap_complete::Shell;
use std::io::Write;

pub fn run(shell: Shell) -> Result<()> {
    let mut stdout = std::io::stdout().lock();
    generate_to_writer(shell, &mut stdout)
}

pub(crate) fn generate_to_writer<W: Write>(shell: Shell, writer: &mut W) -> Result<()> {
    let mut cmd = Cli::command();
    clap_complete::generate(shell, &mut cmd, "aecli", writer);
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::generate_to_writer;
    use clap_complete::Shell;

    #[test]
    fn generates_non_empty_completions_for_all_supported_shells() {
        for shell in [
            Shell::Bash,
            Shell::Zsh,
            Shell::Fish,
            Shell::PowerShell,
            Shell::Elvish,
        ] {
            let mut buf = Vec::new();
            generate_to_writer(shell, &mut buf).unwrap();
            let script = String::from_utf8(buf).unwrap();
            assert!(
                !script.trim().is_empty(),
                "expected non-empty completion script for {shell:?}"
            );
            assert!(
                script.contains("aecli"),
                "expected completion script for {shell:?} to reference aecli"
            );
        }
    }
}
