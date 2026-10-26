//! Test-only `SQLite` attribution and cache experiment inputs. No unsafe connection introspection.
use rusqlite::{Connection, Statement, StatementStatus};
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatementWork {
    runs: i32,
    vm_steps: i32,
    full_scan_steps: i32,
    sorts: i32,
    automatic_indexes: i32,
    reprepares: i32,
    statement_memory_bytes: i32,
}
impl StatementWork {
    pub fn read(statement: &Statement<'_>) -> Self {
        Self {
            runs: statement.get_status(StatementStatus::Run),
            vm_steps: statement.get_status(StatementStatus::VmStep),
            full_scan_steps: statement.get_status(StatementStatus::FullscanStep),
            sorts: statement.get_status(StatementStatus::Sort),
            automatic_indexes: statement.get_status(StatementStatus::AutoIndex),
            reprepares: statement.get_status(StatementStatus::RePrepare),
            statement_memory_bytes: statement.get_status(StatementStatus::MemUsed),
        }
    }
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppendSqlWork {
    pub node_insert: StatementWork,
    pub source_evidence: StatementWork,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub enum CacheMode {
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "64mib")]
    Cache64MiB,
    #[serde(rename = "compare")]
    Compare,
}
impl std::str::FromStr for CacheMode {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "default" => Ok(Self::Default),
            "64mib" => Ok(Self::Cache64MiB),
            "compare" => Ok(Self::Compare),
            _ => Err("cache mode must be default, 64mib or compare"),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CachePolicy {
    Default,
    Cache64MiB,
}
impl CacheMode {
    pub fn cases(self, iteration: usize) -> Vec<(CachePolicy, bool)> {
        let policies = match self {
            Self::Default => vec![CachePolicy::Default],
            Self::Cache64MiB => vec![CachePolicy::Cache64MiB],
            Self::Compare if iteration.is_multiple_of(2) => {
                vec![CachePolicy::Default, CachePolicy::Cache64MiB]
            }
            Self::Compare => vec![CachePolicy::Cache64MiB, CachePolicy::Default],
        };
        policies
            .into_iter()
            .flat_map(|policy| {
                [iteration.is_multiple_of(2), !iteration.is_multiple_of(2)].map(|observe| (policy, observe))
            })
            .collect()
    }
}
impl CachePolicy {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Cache64MiB => "64mib",
        }
    }
    pub fn configure(self, connection: &Connection) -> rusqlite::Result<()> {
        if self == Self::Cache64MiB {
            // Only the experiment changes this connection-local setting, before fixture seeding.
            connection.pragma_update(None, "cache_size", -65_536)?;
        }
        Ok(())
    }
}
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SqliteSettings {
    cache_size_pragma: i64,
    page_size_bytes: i64,
    cache_spill_pragma: i64,
    journal_mode: String,
    synchronous: i64,
    temp_store: i64,
}
impl SqliteSettings {
    pub fn read(connection: &Connection) -> rusqlite::Result<Self> {
        Ok(Self {
            cache_size_pragma: connection.pragma_query_value(None, "cache_size", |row| row.get(0))?,
            page_size_bytes: connection.pragma_query_value(None, "page_size", |row| row.get(0))?,
            cache_spill_pragma: connection.pragma_query_value(None, "cache_spill", |row| row.get(0))?,
            journal_mode: connection.pragma_query_value(None, "journal_mode", |row| row.get(0))?,
            synchronous: connection.pragma_query_value(None, "synchronous", |row| row.get(0))?,
            temp_store: connection.pragma_query_value(None, "temp_store", |row| row.get(0))?,
        })
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn resident_bytes() -> Option<u64> {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    std::str::from_utf8(&output.stdout)
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub const fn resident_bytes() -> Option<u64> {
    None
}

#[test]
fn cache_experiment_is_bounded_and_keeps_other_settings() -> Result<(), Box<dyn std::error::Error>> {
    let connection = Connection::open_in_memory()?;
    let initial = SqliteSettings::read(&connection)?;
    CachePolicy::Default.configure(&connection)?;
    assert_eq!(SqliteSettings::read(&connection)?, initial);
    CachePolicy::Cache64MiB.configure(&connection)?;
    let enlarged = SqliteSettings::read(&connection)?;
    assert_eq!(enlarged.cache_size_pragma, -65_536);
    assert_eq!(enlarged.page_size_bytes, initial.page_size_bytes);
    assert_eq!(enlarged.journal_mode, initial.journal_mode);
    assert_eq!(enlarged.synchronous, initial.synchronous);
    assert_eq!(enlarged.temp_store, initial.temp_store);
    assert!("unbounded".parse::<CacheMode>().is_err());
    assert_eq!(
        CacheMode::Compare.cases(0),
        vec![
            (CachePolicy::Default, true),
            (CachePolicy::Default, false),
            (CachePolicy::Cache64MiB, true),
            (CachePolicy::Cache64MiB, false)
        ]
    );
    assert_eq!(
        CacheMode::Compare.cases(1),
        vec![
            (CachePolicy::Cache64MiB, false),
            (CachePolicy::Cache64MiB, true),
            (CachePolicy::Default, false),
            (CachePolicy::Default, true)
        ]
    );
    Ok(())
}

#[test]
fn statement_counters_cover_real_executions() -> rusqlite::Result<()> {
    let connection = Connection::open_in_memory()?;
    connection.execute_batch("CREATE TABLE probe(id INTEGER PRIMARY KEY, value INTEGER)")?;
    let mut insert = connection.prepare("INSERT INTO probe VALUES (?1,?2)")?;
    for index in 0..3 {
        insert.execute([index, index + 1])?;
    }
    let work = StatementWork::read(&insert);
    assert_eq!(work.runs, 3);
    assert!(work.vm_steps > 0);
    assert_eq!(work.full_scan_steps, 0);
    assert_eq!(work.sorts, 0);
    assert!(work.statement_memory_bytes > 0);
    Ok(())
}
