CREATE TABLE steps (
    idx INTEGER PRIMARY KEY, step_type INTEGER, status INTEGER, step_format INTEGER,
    metadata BLOB, error_details BLOB, step_payload BLOB
);
INSERT INTO steps VALUES (0, 14, 3, 0, NULL, NULL, NULL);
-- Metadata field 4 holds a tool request with ID a, name read_file, and JSON arguments {}.
-- Error field 2 is "file does not exist".
INSERT INTO steps VALUES (1, 132, 7, 0, x'22120a01611209726561645f66696c651a027b7d', x'121366696c6520646f6573206e6f74206578697374', NULL);
-- A successful command recorded its serialized output and usage.
INSERT INTO steps VALUES (2, 132, 3, 0, x'22480a0372756e120b72756e5f636f6d6d616e641a347b22436f6d6d616e644c696e65223a226d6b646972206578616d706c65222c2242797061737353616e64626f78223a747275657d4a0f10b81728a8463a076578616d706c65', NULL, x'e2081e121c3a1a50726f6365737320657869746564207769746820636f64652030');
INSERT INTO steps VALUES (3, 132, 3, 8, NULL, NULL, NULL);
INSERT INTO steps VALUES (4, 132, 3, 0, x'ff', NULL, NULL);
INSERT INTO steps VALUES (5, 15, 7, 0, NULL, NULL, NULL);
INSERT INTO steps VALUES (6, 132, 2, 0, x'22180a0770656e64696e671209726561645f66696c651a027b7d', NULL, NULL);
-- A status 3 tool step whose payload is corrupt and has no error is an unsupported record.
INSERT INTO steps VALUES (7, 132, 3, 0, x'22140a0162120b72756e5f636f6d6d616e641a027b7d', NULL, x'ff');
-- The same corrupt payload beside an error message keeps the error as its evidence and is not counted.
INSERT INTO steps VALUES (8, 132, 7, 0, x'22120a01631209726561645f66696c651a027b7d', x'121366696c6520646f6573206e6f74206578697374', x'ff');
-- A valid control has an empty payload, which decodes to empty output.
INSERT INTO steps VALUES (9, 132, 3, 0, x'22140a0164120b72756e5f636f6d6d616e641a027b7d', NULL, NULL);
