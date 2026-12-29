// Claude as the tests stand in for it: its list of models, and what one of them says.

export const KEY = "sk-ant-of-ada-4Zwk";

const can = { supported: true };
const effort = { ...can, low: can, medium: can, high: can, max: can };
const every = ["batch", "citations", "code_execution", "context_management", "image_input", "pdf_input", "structured_outputs"];
const SONNET = {
  type: "model",
  id: "claude-sonnet-9",
  display_name: "Claude Sonnet 9",
  line: "sonnet",
  lifecycle: "active",
  created_at: "2027-02-01T00:00:00Z",
  deprecated_at: null,
  max_input_tokens: 1_000_000,
  max_tokens: 128_000,
  capabilities: { ...Object.fromEntries(every.map((name) => [name, can])), effort, thinking: { ...can, types: { adaptive: can, enabled: can } } },
};

export const listed = { data: [SONNET], has_more: false, first_id: null, last_id: null };

/** A message of the model that holds `answer`. */
export const says = (answer) => ({
  id: "msg_1",
  type: "message",
  role: "assistant",
  model: SONNET.id,
  content: [{ type: "text", text: JSON.stringify(answer) }],
  stop_reason: "end_turn",
  stop_sequence: null,
  usage: { input_tokens: 1, output_tokens: 1 },
});
