//! The questions of the core's `ask` as tools for an agent, over the Model
//! Context Protocol. The app's chat starts this beside the AI program, which
//! has no shell there and so cannot type the command.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use stocrates_ai::ask::{COMMANDS, Command, Desk, Shape};
use stocrates_core::prices::PriceSource;
use tokio::io::{AsyncRead, AsyncWrite};

/// The name the tools go by with an agent's program.
pub const SERVER: &str = "stocks";

pub struct Tools<P: PriceSource> {
    desk: Arc<Desk<P>>,
}

/// What a question takes, as the protocol describes it.
fn schema(command: &Command) -> Map<String, Value> {
    let mut takes = Map::new();
    for argument in command.arguments {
        let about = argument.about;
        takes.insert(
            argument.name.to_string(),
            match argument.shape {
                Shape::Text => json!({"type": "string", "description": about}),
                Shape::Symbols => json!({
                    "type": "array",
                    "items": {"type": "string"},
                    "description": about,
                }),
                Shape::Number => json!({"type": "number", "description": about}),
                Shape::OneOf(words) => json!({
                    "type": "string",
                    "enum": words,
                    "description": about,
                }),
            },
        );
    }
    let needed: Vec<&str> = command
        .arguments
        .iter()
        .filter(|a| a.required)
        .map(|a| a.name)
        .collect();
    let schema = json!({
        "type": "object",
        "properties": takes,
        "required": needed,
        "additionalProperties": false,
    });
    schema.as_object().cloned().unwrap_or_default()
}

fn tool(command: &Command) -> Tool {
    let reads = ToolAnnotations::new()
        .read_only(true)
        .open_world(command.goes_out);
    Tool::new(command.name, command.about, schema(command)).with_annotations(reads)
}

impl<P: PriceSource> Tools<P> {
    pub fn new(desk: Desk<P>) -> Self {
        Self {
            desk: Arc::new(desk),
        }
    }

    /// Answers over the standard input and output, until the other side closes.
    pub async fn serve(self) -> Result<(), String> {
        let (input, output) = rmcp::transport::stdio();
        self.serve_on(input, output).await
    }

    async fn serve_on(
        self,
        input: impl AsyncRead + Send + Unpin + 'static,
        output: impl AsyncWrite + Send + Unpin + 'static,
    ) -> Result<(), String> {
        let running = ServiceExt::serve(self, (input, output))
            .await
            .map_err(|e| format!("The tools could not be offered: {e}"))?;
        running.waiting().await.map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl<P: PriceSource> ServerHandler for Tools<P> {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(SERVER, env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(
        &self,
        _page: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult {
            tools: COMMANDS.iter().map(tool).collect(),
            ..Default::default()
        })
    }

    async fn call_tool(
        &self,
        asked: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let with = asked.arguments.unwrap_or_default();
        let answer = self.desk.answer(&asked.name, &with).await;
        Ok(match answer {
            Ok(said) => CallToolResult::success(vec![ContentBlock::text(said)]),
            // The agent reads why, and can ask again in another way.
            Err(why) => CallToolResult::error(vec![ContentBlock::text(why)]),
        }
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stocrates_core::market::sample::SampleMarket;
    use stocrates_core::prices::replay::ReplayPrices;
    use stocrates_core::{Engine, Paths, Settings};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    /// Says these to the tools, one after another, and gives what each request was
    /// answered.
    async fn told(root: &tempfile::TempDir, lines: &[Value]) -> Vec<Value> {
        let engine = Engine::new(
            Paths::under(root.path()),
            ReplayPrices::new("/nowhere"),
            Settings::default(),
            time::macros::date!(2026 - 01 - 03),
            std::time::Duration::ZERO,
        );
        let desk = Desk::new(Arc::new(engine), Arc::new(SampleMarket::default()), None);
        let (here, there) = tokio::io::duplex(1 << 20);
        let (input, output) = tokio::io::split(there);
        let served = tokio::spawn(Tools::new(desk).serve_on(input, output));
        let (from, mut to) = tokio::io::split(here);
        let mut from = BufReader::new(from).lines();
        let mut answers = Vec::new();
        for line in lines {
            to.write_all(format!("{line}\n").as_bytes()).await.unwrap();
            // A line without a number asks for no answer.
            if line.get("id").is_some() {
                let answer = from.next_line().await.unwrap().unwrap();
                answers.push(serde_json::from_str(&answer).unwrap());
            }
        }
        to.shutdown().await.unwrap();
        drop((from, to));
        served.await.unwrap().unwrap();
        answers
    }

    #[tokio::test]
    async fn an_agent_is_told_of_every_question_and_gets_its_answers() {
        let root = tempfile::tempdir().unwrap();
        let hello = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "a test", "version": "1"},
        }});
        let call = |id: u32, name: &str, with: Value| {
            json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": name, "arguments": with}})
        };
        let answers = told(
            &root,
            &[
                hello,
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
                call(3, "quote", json!({"symbols": ["SMPX"]})),
                call(4, "portfolio", json!({})),
            ],
        )
        .await;
        assert_eq!(answers[0]["result"]["serverInfo"]["name"], SERVER);
        let tools = answers[1]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), COMMANDS.len());
        for tool in tools {
            assert_eq!(tool["annotations"]["readOnlyHint"], true, "{tool}");
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
        }
        let compare = tools.iter().find(|t| t["name"] == "compare").unwrap();
        let takes = &compare["inputSchema"]["properties"];
        assert_eq!(takes["symbols"]["type"], "array");
        assert!(takes["range"]["enum"].as_array().unwrap().len() > 3);
        assert_eq!(compare["inputSchema"]["required"], json!(["symbols"]));
        let said = |i: usize| answers[i]["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            said(2).starts_with("SMPX  Sample 500 Index Fund"),
            "{}",
            said(2)
        );
        assert_ne!(answers[2]["result"]["isError"], true);
        // What went wrong is an answer too, which the agent can act on.
        assert_eq!(answers[3]["result"]["isError"], true);
        assert!(said(3).contains("has not worked out any figures yet"));
    }
}
