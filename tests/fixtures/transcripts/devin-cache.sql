CREATE TABLE sessions (id TEXT PRIMARY KEY, main_chain_id INTEGER);
CREATE TABLE message_nodes (
    session_id TEXT, node_id INTEGER, parent_node_id INTEGER, chat_message TEXT,
    PRIMARY KEY (session_id, node_id)
);
INSERT INTO sessions VALUES ('cache', 2);
INSERT INTO message_nodes VALUES
    ('cache', 0, NULL, '{"role": "user"}'),
    ('cache', 1, 0, '{"role": "assistant", "message_id": "a", "metadata": {"generation_model": "swe-example", "metrics": {"input_tokens": 100, "cache_read_tokens": 30000, "cache_creation_tokens": 0, "output_tokens": 5}}}'),
    ('cache', 2, 1, '{"role": "assistant", "message_id": "b", "metadata": {"generation_model": "swe-example", "metrics": {"input_tokens": 100, "cache_read_tokens": 0, "cache_creation_tokens": 30000, "output_tokens": 5}}}');
