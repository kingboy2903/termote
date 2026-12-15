//! The custom commands and skills a pane's agent has loaded: the project's,
//! the user's, its plugins' and its own (GET …/agent/commands,
//! server/agent_commands.go). The agent's built-ins are the app's own list.

use crate::api::{ApiResult, Client};
use crate::http::segment;
use serde::Deserialize;

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentCommand {
    pub name: String,
    pub description: String,
    /// project, user, plugin, system or custom (an agent's command whose
    /// origin it does not tell: OpenCode's).
    pub source: String,
    /// command or skill.
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
struct CommandList {
    commands: Vec<AgentCommand>,
}

impl Client {
    /// The pane's agent's custom commands and skills, never their bodies.
    pub async fn agent_commands(&self, pane: &str) -> ApiResult<Vec<AgentCommand>> {
        let l: CommandList = self.get(&format!("/api/mux/panes/{}/agent/commands", segment(pane))).await?;
        Ok(l.commands)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_commands() {
        let l: CommandList = serde_json::from_str(
            r#"{"commands":[{"name":"review-pr","description":"Review a PR","source":"project","kind":"command"},
            {"name":"pdf","source":"plugin","kind":"skill"}]}"#,
        )
        .unwrap();
        assert_eq!(l.commands.len(), 2);
        assert_eq!(l.commands[0].description, "Review a PR");
        assert_eq!(l.commands[1].kind, "skill");
        assert_eq!(l.commands[1].description, "");
        let empty: CommandList = serde_json::from_str("{}").unwrap();
        assert!(empty.commands.is_empty());
    }
}
