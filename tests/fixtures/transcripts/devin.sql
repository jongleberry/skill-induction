CREATE TABLE sessions (id TEXT PRIMARY KEY, main_chain_id INTEGER);
CREATE TABLE message_nodes (
    session_id TEXT, node_id INTEGER, parent_node_id INTEGER, chat_message TEXT,
    PRIMARY KEY (session_id, node_id)
);
INSERT INTO sessions VALUES ('native-chain', 4);
INSERT INTO message_nodes VALUES ('native-chain', 0, NULL, '{"role":"user"}');
INSERT INTO message_nodes VALUES ('native-chain', 1, 0, '{"role":"assistant","tool_calls":[{"id":"old","name":"old_tool","arguments":{}}]}');
INSERT INTO message_nodes VALUES ('native-chain', 2, 1, '{"role":"tool","tool_call_id":"old","content":"exit: 127"}');
INSERT INTO message_nodes VALUES ('native-chain', 3, 0, '{"role":"assistant","tool_calls":[{"id":"new","name":"exec","arguments":{"command":"active-tool"}}]}');
INSERT INTO message_nodes VALUES ('native-chain', 4, 3, '{"role":"tool","tool_call_id":"new","content":"exit: 127"}');
INSERT INTO message_nodes VALUES ('native-chain', 5, 4, '{"role":"system"}');
INSERT INTO message_nodes VALUES ('native-chain', 6, 5, '{');
UPDATE sessions SET main_chain_id = 6 WHERE id = 'native-chain';
