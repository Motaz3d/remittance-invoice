-- المخطط المرجعي (للتوثيق). التطبيق ينشئ الجداول من db.rs (نفس البنية).

CREATE TABLE IF NOT EXISTS parties (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    full_name TEXT NOT NULL,
    national_id TEXT UNIQUE,
    address_line TEXT,
    city TEXT,
    phone TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS currencies (
    code TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    rate_to_base REAL NOT NULL DEFAULT 1.0
);

CREATE TABLE IF NOT EXISTS transactions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ref_number TEXT NOT NULL UNIQUE,
    date TEXT NOT NULL,
    source_currency TEXT NOT NULL,
    target_currency TEXT NOT NULL,
    amount_source REAL NOT NULL,
    amount_target REAL NOT NULL,
    rate REAL NOT NULL,
    sender_id INTEGER REFERENCES parties(id),
    receiver_id INTEGER REFERENCES parties(id),
    fee REAL NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'issued'
);

CREATE TABLE IF NOT EXISTS invoices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    invoice_number TEXT NOT NULL UNIQUE,
    transaction_id INTEGER NOT NULL REFERENCES transactions(id),
    central_ref TEXT NOT NULL,
    fingerprint TEXT NOT NULL,
    issued_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,
    role TEXT NOT NULL DEFAULT 'operator'
);
