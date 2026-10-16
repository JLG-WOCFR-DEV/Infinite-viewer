//! Test-only complete state fingerprints. Digests never expose catalogue field contents.
use rusqlite::{Connection, types::ValueRef};
use sha2::{Digest, Sha256};

type StateResult<T> = Result<T, Box<dyn std::error::Error>>;
const QUERIES: [&str; 8] = [
    "SELECT * FROM boards ORDER BY id",
    "SELECT * FROM board_nodes ORDER BY id",
    "SELECT * FROM board_node_sources ORDER BY node_id",
    "SELECT * FROM board_spatial_entries ORDER BY spatial_id",
    "SELECT * FROM board_spatial_index ORDER BY spatial_id",
    "SELECT * FROM board_history ORDER BY board_id,sequence",
    "SELECT * FROM board_history_state ORDER BY board_id",
    "SELECT * FROM board_operation_receipts ORDER BY operation_id",
];

// Preserve the previous algorithm for the explicit diagnostic comparison only.
pub fn legacy_digest(connection: &Connection) -> StateResult<[u8; 32]> {
    let mut hash = Sha256::new();
    for query in QUERIES {
        hash.update(query.as_bytes());
        let mut statement = connection.prepare(query)?;
        let columns = statement.column_count();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            for column in 0..columns {
                hash.update(format!("{:?}", row.get::<_, rusqlite::types::Value>(column)?));
            }
        }
    }
    Ok(hash.finalize().into())
}

fn bytes(hash: &mut Sha256, value: &[u8]) -> StateResult<()> {
    hash.update(u64::try_from(value.len())?.to_le_bytes());
    hash.update(value);
    Ok(())
}

fn append_query(hash: &mut Sha256, connection: &Connection, query: &str) -> StateResult<()> {
    bytes(hash, query.as_bytes())?;
    let mut statement = connection.prepare(query)?;
    let columns = statement.column_count();
    hash.update(u64::try_from(columns)?.to_le_bytes());
    let mut rows = statement.query([])?;
    let mut count = 0_u64;
    while let Some(row) = rows.next()? {
        count += 1;
        hash.update([0xfe]);
        for column in 0..columns {
            match row.get_ref(column)? {
                ValueRef::Null => hash.update([0]),
                ValueRef::Integer(value) => {
                    hash.update([1]);
                    hash.update(value.to_le_bytes());
                }
                ValueRef::Real(value) => {
                    hash.update([2]);
                    hash.update(value.to_bits().to_le_bytes());
                }
                ValueRef::Text(value) => {
                    hash.update([3]);
                    bytes(hash, value)?;
                }
                ValueRef::Blob(value) => {
                    hash.update([4]);
                    bytes(hash, value)?;
                }
            }
        }
    }
    hash.update([0xff]);
    hash.update(count.to_le_bytes());
    Ok(())
}

pub fn digest(connection: &Connection) -> StateResult<[u8; 32]> {
    let mut hash = Sha256::new();
    for query in QUERIES {
        append_query(&mut hash, connection, query)?;
    }
    Ok(hash.finalize().into())
}

fn sample_digest(connection: &Connection) -> StateResult<[u8; 32]> {
    let mut hash = Sha256::new();
    append_query(&mut hash, connection, "SELECT * FROM sample ORDER BY rowid")?;
    Ok(hash.finalize().into())
}

#[test]
fn state_hash_distinguishes_storage_types_and_exact_bytes() -> StateResult<()> {
    use rusqlite::types::Value;
    let connection = Connection::open_in_memory()?;
    connection.execute_batch("CREATE TABLE sample(value)")?;
    let values = [
        Value::Null,
        Value::Integer(0),
        Value::Integer(1),
        Value::Integer(i64::MAX),
        Value::Real(0.0),
        Value::Real(1.0),
        Value::Real(1.000_000_000_000_000_2),
        Value::Text(String::new()),
        Value::Text("Null".into()),
        Value::Text("a\0b — été".into()),
        Value::Blob(vec![]),
        Value::Blob(b"Null".to_vec()),
        Value::Blob(b"a\0b \xff".to_vec()),
    ];
    let mut digests = std::collections::HashSet::new();
    for value in values {
        connection.execute("DELETE FROM sample", [])?;
        connection.execute("INSERT INTO sample VALUES (?1)", [value])?;
        let digest = sample_digest(&connection)?;
        assert_eq!(sample_digest(&connection)?, digest);
        assert!(
            digests.insert(digest),
            "different values must change the state fingerprint"
        );
    }
    Ok(())
}

#[test]
fn state_hash_preserves_cell_row_and_schema_boundaries() -> StateResult<()> {
    let connection = Connection::open_in_memory()?;
    connection.execute_batch("CREATE TABLE sample(first TEXT, second TEXT)")?;
    let mut digests = std::collections::HashSet::new();
    for values in [
        ["a", "bc"],
        ["ab", "c"],
        ["", "abc"],
        ["abc", ""],
        ["a\0", "bc"],
        ["a", "\0bc"],
    ] {
        connection.execute("DELETE FROM sample", [])?;
        connection.execute("INSERT INTO sample VALUES (?1,?2)", values)?;
        assert!(digests.insert(sample_digest(&connection)?));
    }
    connection.execute_batch("DELETE FROM sample; INSERT INTO sample VALUES ('a','b')")?;
    let two_columns = sample_digest(&connection)?;
    connection.execute_batch(
        "DROP TABLE sample; CREATE TABLE sample(value TEXT); INSERT INTO sample VALUES ('a'),('b')",
    )?;
    let two_rows = sample_digest(&connection)?;
    assert_ne!(two_rows, two_columns);
    connection.execute_batch("DELETE FROM sample; INSERT INTO sample VALUES ('b'),('a')")?;
    assert_ne!(sample_digest(&connection)?, two_rows);
    connection.execute_batch("DELETE FROM sample; INSERT INTO sample VALUES ('ab')")?;
    assert_ne!(sample_digest(&connection)?, two_rows);
    let one_row = sample_digest(&connection)?;
    connection.execute_batch("DELETE FROM sample")?;
    assert_ne!(sample_digest(&connection)?, one_row);
    Ok(())
}
