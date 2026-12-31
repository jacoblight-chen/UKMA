//! RM-E5: the eight wire-facing request types of the memory domain that
//! silently accepted (and dropped) a field their published schema does not
//! declare now refuse it.
//!
//! - positive: every declared shape still decodes, and a defaulted type
//!   (`gateway.logs`, whose fields are all optional) still accepts `{}`;
//! - negative: an undeclared field is refused by name — it is *not* silently
//!   dropped, which is what a client would otherwise never learn about;
//! - the refusal is a serde-level error (the gateway maps it to
//!   `INVALID_SCHEMA`), so an authorized caller sending a typo is told, not
//!   served a quietly different request.

use memory_domain::domain::{
    GatewayContextRemainingRequest, KanbanBoardCreateRequest, KanbanBoardListRequest,
    KanbanCardCreateRequest, KanbanCardGetRequest, KanbanCardTransitionRequest, LogsRequest,
    OverviewRequest,
};
use serde_json::{json, Value};

fn decode<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|error| error.to_string())
}

/// Positive: the declared shape decodes for every one of the eight types.
#[test]
fn the_declared_shape_still_decodes() {
    assert_eq!(
        decode::<OverviewRequest>(&json!({})).expect("overview"),
        OverviewRequest {}
    );
    assert_eq!(
        decode::<GatewayContextRemainingRequest>(&json!({})).expect("context remaining"),
        GatewayContextRemainingRequest {}
    );
    assert_eq!(
        decode::<KanbanBoardListRequest>(&json!({})).expect("board list"),
        KanbanBoardListRequest {}
    );

    let empty = decode::<LogsRequest>(&json!({})).expect("logs defaults");
    assert_eq!(empty, LogsRequest::default());
    let filtered = decode::<LogsRequest>(&json!({"key_id": "k1", "limit": 5})).expect("logs");
    assert_eq!(filtered.key_id.as_deref(), Some("k1"));
    assert_eq!(filtered.limit, Some(5));

    assert_eq!(
        decode::<KanbanBoardCreateRequest>(&json!({"board_id": "b1"})).expect("board create"),
        KanbanBoardCreateRequest {
            board_id: "b1".to_string(),
        }
    );
    let card = decode::<KanbanCardCreateRequest>(
        &json!({"board_id": "b1", "card_id": "c1", "title": "t"}),
    )
    .expect("card create");
    assert_eq!(card.card_id, "c1");
    assert!(card.goal.is_none());

    assert_eq!(
        decode::<KanbanCardGetRequest>(&json!({"board_id": "b1", "card_id": "c1"}))
            .expect("card get")
            .card_id,
        "c1"
    );

    let transition = decode::<KanbanCardTransitionRequest>(
        &json!({"board_id": "b1", "card_id": "c1", "transition": "claim", "agent_id": "a1"}),
    )
    .expect("card transition");
    assert_eq!(transition.agent_id.as_deref(), Some("a1"));
}

/// Negative: an undeclared field is refused and named, for all eight types.
#[test]
fn an_undeclared_field_is_refused_and_named() {
    let cases: Vec<(&str, Value)> = vec![
        ("gateway.overview", json!({})),
        ("gateway.context_remaining", json!({})),
        ("kanban.board_list", json!({})),
        ("gateway.logs", json!({})),
        ("kanban.board_create", json!({"board_id": "b1"})),
        (
            "kanban.card_create",
            json!({"board_id": "b1", "card_id": "c1", "title": "t"}),
        ),
        (
            "kanban.card_get",
            json!({"board_id": "b1", "card_id": "c1"}),
        ),
        (
            "kanban.card_transition",
            json!({"board_id": "b1", "card_id": "c1", "transition": "claim", "agent_id": "a1"}),
        ),
    ];

    fn with_extra(mut value: Value) -> Value {
        value
            .as_object_mut()
            .expect("a request object")
            .insert("nope".to_string(), json!("nope"));
        value
    }

    let mut refused = 0;
    let check = |result: Result<(), String>, operation: &str| {
        let error = result.expect_err(operation);
        assert!(
            error.contains("unknown field `nope`"),
            "{operation}: the refusal must name the field, got `{error}`"
        );
    };

    for (operation, payload) in &cases {
        let extra = with_extra(payload.clone());
        let result = match *operation {
            "gateway.overview" => decode::<OverviewRequest>(&extra).map(|_| ()),
            "gateway.context_remaining" => {
                decode::<GatewayContextRemainingRequest>(&extra).map(|_| ())
            }
            "kanban.board_list" => decode::<KanbanBoardListRequest>(&extra).map(|_| ()),
            "gateway.logs" => decode::<LogsRequest>(&extra).map(|_| ()),
            "kanban.board_create" => decode::<KanbanBoardCreateRequest>(&extra).map(|_| ()),
            "kanban.card_create" => decode::<KanbanCardCreateRequest>(&extra).map(|_| ()),
            "kanban.card_get" => decode::<KanbanCardGetRequest>(&extra).map(|_| ()),
            "kanban.card_transition" => decode::<KanbanCardTransitionRequest>(&extra).map(|_| ()),
            other => panic!("unhandled operation {other}"),
        };
        check(result, operation);
        refused += 1;
    }
    assert_eq!(refused, 8, "all eight wire-facing types were exercised");
}
