CREATE TABLE sessions (id TEXT PRIMARY KEY, working_directory TEXT NOT NULL, main_chain_id INTEGER);
CREATE TABLE message_nodes (
    session_id TEXT NOT NULL, node_id INTEGER NOT NULL, parent_node_id INTEGER,
    chat_message TEXT NOT NULL, created_at INTEGER NOT NULL, UNIQUE (session_id, node_id)
);
INSERT INTO sessions VALUES ('s1', '/home/dev/app', 4), ('s-export', '/home/dev/app', 0);
-- Node 3 is a branch's copy of node 1. Input counts leave out cache reads and writes.
INSERT INTO message_nodes VALUES
    ('s1', 0, NULL, '{"role":"user"}', 1796889600),
    ('s1', 1, 0, '{"role": "assistant", "message_id": "a", "metadata": {"generation_model": "swe-example", "metrics": {"input_tokens": 100, "cache_read_tokens": 900, "cache_creation_tokens": 50, "output_tokens": 7}}}', 1796889601),
    ('s1', 2, 1, '{"role": "assistant", "message_id": "b", "metadata": {"generation_model": "swe-example", "metrics": {"input_tokens": 10, "cache_read_tokens": 1050, "cache_creation_tokens": 0, "output_tokens": 8}}}', 1796889602),
    ('s1', 3, 0, '{"role": "assistant", "message_id": "a", "metadata": {"generation_model": "swe-example", "metrics": {"input_tokens": 100, "cache_read_tokens": 900, "cache_creation_tokens": 50, "output_tokens": 7}}}', 1796889603),
    ('s1', 4, 3, '{', 1796889604),
    ('s-export', 0, NULL, '{"role": "assistant", "message_id": "c", "metadata": {"generation_model": "swe-example", "metrics": {"input_tokens": 1, "cache_read_tokens": 2, "cache_creation_tokens": 0, "output_tokens": 3}}}', 1796889600);
