use std::env;
use std::path::PathBuf;

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .as_library("TcCore");
    slint_build::compile_with_config("ui/app.slint", config).expect("the interface didn't compile");
    println!("cargo:rerun-if-changed=build.rs");
    share_c();
}

/// The modules use the core's SQLite and its hashing (aws-lc), so there's one of
/// each in the program. Rust gives a library's Rust names to whoever loads it,
/// but not the names of C code inside it, and some of rusqlite and aws-lc-rs is
/// compiled into the module that calls it. These are the names it asks for.
fn share_c() {
    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        // beside the list rustc hands over: the linker (rust-lld) takes both
        Ok("linux") => {
            let list = PathBuf::from(env::var("OUT_DIR").unwrap()).join("c-names.ver");
            std::fs::write(&list, "{ global: sqlite3_*; aws_lc_*; };\n").expect("the list of C names");
            println!("cargo:rustc-link-arg=-Wl,--version-script={}", list.display());
        }
        Ok("macos") => {
            for names in ["_sqlite3_*", "_aws_lc_*"] {
                println!("cargo:rustc-link-arg=-Wl,-exported_symbol,{names}");
            }
        }
        // no patterns here: each by its name
        Ok("windows") => {
            for name in SQLITE {
                println!("cargo:rustc-link-arg=/EXPORT:sqlite3_{name}");
            }
            let aws = aws_lc();
            for name in AWS_LC {
                println!("cargo:rustc-link-arg=/EXPORT:{aws}_{name}");
            }
        }
        _ => {}
    }
}

/// aws-lc puts its version in front of its names: "aws_lc_0_47_0".
fn aws_lc() -> String {
    let lock = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock.display());
    let text = std::fs::read_to_string(&lock).expect("Cargo.lock");
    let version = text
        .split("name = \"aws-lc-sys\"")
        .nth(1)
        .and_then(|rest| rest.split('"').nth(1))
        .expect("aws-lc-sys in Cargo.lock");
    format!("aws_lc_{}", version.replace('.', "_"))
}

/// What the parts of aws-lc-rs that end up in a module call of aws-lc: hashes,
/// HMACs, and the ciphers of a connection (TLS and QUIC, in Minigames).
const AWS_LC: &[&str] = &[
    "CRYPTO_memcmp", "EVP_AEAD_CTX_free", "EVP_AEAD_CTX_init", "EVP_AEAD_CTX_init_with_direction",
    "EVP_AEAD_CTX_new", "EVP_AEAD_CTX_open", "EVP_AEAD_CTX_open_gather", "EVP_AEAD_CTX_seal",
    "EVP_AEAD_CTX_seal_scatter", "EVP_AEAD_CTX_zero", "EVP_DigestFinal", "EVP_DigestInit_ex",
    "EVP_DigestUpdate", "EVP_MD_CTX_cleanup", "EVP_MD_CTX_copy", "EVP_MD_CTX_init", "EVP_PKEY_free", "HMAC",
    "HMAC_CTX_cleanup", "HMAC_CTX_copy_ex", "HMAC_CTX_init", "HMAC_Final", "HMAC_Init_ex", "HMAC_Update",
    "OPENSSL_free", "RAND_bytes",
];

/// What rusqlite calls of SQLite (its source's `ffi::sqlite3_…`), and sqlx, which the
/// Sumidoku server in Read has (`vendor/sqlx-sqlite`).
const SQLITE: &[&str] = &[
    "aggregate_context", "auto_extension", "backup_finish", "backup_init", "backup_pagecount",
    "backup_remaining", "backup_step", "bind_blob64", "bind_double", "bind_int", "bind_int64", "bind_null",
    "bind_parameter_count", "bind_parameter_index", "bind_parameter_name", "bind_pointer", "bind_text64",
    "bind_zeroblob64", "blob_bytes", "blob_close", "blob_open", "blob_read", "blob_reopen", "blob_write",
    "busy_handler", "busy_timeout", "cancel_auto_extension", "changes", "changes64", "clear_bindings", "close",
    "collation_needed", "column_blob", "column_bytes", "column_count", "column_database_name",
    "column_decltype", "column_double", "column_int", "column_int64", "column_name", "column_name16", "column_origin_name",
    "column_table_name", "column_text", "column_type", "column_value", "commit_hook", "config",
    "context_db_handle", "create_collation", "create_collation_v2", "create_function", "create_function_v2", "create_module_v2",
    "create_window_function", "db_cacheflush", "db_config", "db_filename", "db_handle", "db_name",
    "db_readonly", "db_release_memory", "declare_vtab", "deserialize", "enable_load_extension", "errcode",
    "errmsg", "error_offset", "errstr", "exec", "expanded_sql", "extended_errcode", "extended_result_codes",
    "file_control", "finalize", "free", "get_autocommit", "get_auxdata", "get_clientdata", "interrupt",
    "is_interrupted", "keyword_check", "last_insert_rowid", "libversion", "libversion_number", "limit",
    "load_extension", "log", "malloc", "malloc64", "mutex_alloc", "mutex_free", "next_stmt", "open", "open_v2",
    "prepare_v2", "prepare_v3", "progress_handler", "reset", "reset_auto_extension", "result_blob64",
    "result_double", "result_error", "result_error_code", "result_error_nomem", "result_error_toobig",
    "result_int", "result_int64", "result_null", "result_pointer", "result_subtype", "result_text64", "result_value",
    "result_zeroblob64", "rollback_hook", "serialize", "set_authorizer", "set_auxdata", "set_clientdata",
    "set_errmsg", "sql", "step", "stmt_busy", "stmt_isexplain", "stmt_readonly", "stmt_status",
    "table_column_metadata", "threadsafe", "total_changes64", "trace_v2", "txn_state", "unlock_notify",
    "update_hook", "user_data", "value_blob", "value_bytes", "value_double", "value_dup", "value_free",
    "value_frombind", "value_int", "value_int64", "value_nochange",
    "value_pointer", "value_subtype", "value_text", "value_type", "vtab_collation", "vtab_config",
    "vtab_distinct", "vtab_in", "vtab_in_first", "vtab_in_next", "vtab_nochange", "vtab_on_conflict",
    "vtab_rhs_value", "wal_autocheckpoint", "wal_checkpoint_v2", "wal_hook",
];
