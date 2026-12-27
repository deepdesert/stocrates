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

    /// Answers until the other side closes.
    pub async fn serve(self) -> Result<(), String> {
        let running = self
            .serve_with_stdio()
            .await
            .map_err(|e| format!("The tools could not be offered: {e}"))?;
        running.waiting().await.map_err(|e| e.to_string())?;
        Ok(())
    }

    async fn serve_with_stdio(
        self,
    ) -> Result<rmcp::service::RunningService<RoleServer, Self>, String> {
        ServiceExt::serve(self, rmcp::transport::stdio())
            .await
            .map_err(|e| e.to_string())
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
