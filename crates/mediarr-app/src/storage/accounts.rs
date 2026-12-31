//! The credential writes, made only by offline commands (ADR-005, ADR-007).

use super::*;

/// What is known about an account that was not cleanly created.
#[derive(Debug)]
pub enum CreateError {
    /// An account already exists; nothing was changed.
    Exists,
    /// Nothing was committed.
    NotCreated(StorageError),
    /// The commit reported an error, so it may or may not have happened.
    Uncertain(StorageError),
    /// Committed, but the log could not be confirmed empty.
    NotCheckpointed(StorageError),
}

impl fmt::Display for CreateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const RECONCILE: &str =
            "Before trying again, run `mediarr inspect` and follow docs/DATABASE.md.";
        match self {
            Self::Exists => f.write_str("An account already exists. Nothing was changed."),
            Self::NotCreated(error) => write!(f, "No account was created. {error}"),
            Self::Uncertain(error) => write!(
                f,
                "The account may or may not have been created. {error} {RECONCILE}"
            ),
            Self::NotCheckpointed(error) => write!(
                f,
                "The account was written, but the log could not be emptied, so the server may refuse to start. {error} {RECONCILE}"
            ),
        }
    }
}

impl std::error::Error for CreateError {}

/// The only account, which is an administrator.
#[derive(Debug, PartialEq, Eq)]
pub struct Administrator {
    id: i64,
    pub username: String,
}

/// Why a password was not cleanly replaced.
#[derive(Debug)]
pub enum ChangeError {
    NoAccount,
    /// Not exactly one account, or it is not an administrator.
    UnexpectedAccounts,
    /// Nothing was committed.
    NotChanged(StorageError),
    /// The commit reported an error, so it may or may not have happened.
    Uncertain(StorageError),
    /// Committed, but the log could not be confirmed empty.
    NotCheckpointed(StorageError),
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        const RECONCILE: &str =
            "Before trying again, run `mediarr inspect` and follow docs/DATABASE.md.";
        const NONE: &str = "The password was not changed.";
        match self {
            Self::NoAccount => write!(f, "There is no account. Run `mediarr admin create`. {NONE}"),
            Self::UnexpectedAccounts => write!(
                f,
                "The database does not hold exactly one administrator account, which this version cannot reset. {NONE}"
            ),
            Self::NotChanged(error) => write!(f, "{error} {NONE}"),
            Self::Uncertain(error) => write!(
                f,
                "The password may or may not have been changed. {error} {RECONCILE}"
            ),
            Self::NotCheckpointed(error) => write!(
                f,
                "The password was changed, but the log could not be emptied, so the server may refuse to start. {error} {RECONCILE}"
            ),
        }
    }
}

impl std::error::Error for ChangeError {}

fn only_administrator(connection: &Connection) -> Result<Administrator, ChangeError> {
    let read = |error| ChangeError::NotChanged(database("read the accounts")(error));
    let mut statement = connection
        .prepare("SELECT id, username, role FROM users LIMIT 2")
        .map_err(read)?;
    let mut accounts = statement
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get::<_, String>(2)?))
        })
        .map_err(read)?;
    let (id, username, role) = accounts
        .next()
        .ok_or(ChangeError::NoAccount)?
        .map_err(read)?;
    if accounts.next().is_some() || role != "admin" {
        return Err(ChangeError::UnexpectedAccounts);
    }
    Ok(Administrator { id, username })
}

fn any_account(connection: &Connection) -> rusqlite::Result<bool> {
    connection.query_row("SELECT EXISTS (SELECT 1 FROM users)", [], |row| row.get(0))
}

impl Store {
    pub fn has_account(&self) -> Result<bool, StorageError> {
        any_account(&self.connection).map_err(database("read the accounts"))
    }

    /// Creates the administrator if there is no account at all. Returns only once the
    /// commit is in the database file and the log is empty.
    pub fn create_first_account(
        &mut self,
        username: &str,
        password_hash: &str,
    ) -> Result<(), CreateError> {
        let failed = |error| CreateError::NotCreated(database("create the account")(error));
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(failed)?;
        if any_account(&transaction).map_err(failed)? {
            return Err(CreateError::Exists);
        }
        transaction
            .execute(
                "INSERT INTO users (username, password_hash, role, created_at) \
                 VALUES (?1, ?2, 'admin', strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
                (username, password_hash),
            )
            .map_err(failed)?;
        transaction
            .commit()
            .map_err(|error| CreateError::Uncertain(database("commit the account")(error)))?;
        self.empty_log().map_err(CreateError::NotCheckpointed)
    }

    /// Moves every commit into the database file.
    fn empty_log(&self) -> Result<(), StorageError> {
        checkpoint(&self.connection)?;
        match entry(&self.log)? {
            Some(log) if log.len() > 0 => Err(StorageError::UnrecoveredLog),
            _ => Ok(()),
        }
    }

    pub fn administrator(&self) -> Result<Administrator, ChangeError> {
        only_administrator(&self.connection)
    }

    pub fn password_hash(&self, administrator: &Administrator) -> Result<String, StorageError> {
        self.connection
            .query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                [administrator.id],
                |row| row.get(0),
            )
            .map_err(database("read the account"))
    }

    /// Replaces only the password hash, if the accounts are still as they were read.
    /// Returns only once the commit is in the database file and the log is empty.
    pub fn replace_password(
        &mut self,
        administrator: &Administrator,
        password_hash: &str,
    ) -> Result<(), ChangeError> {
        let failed = |error| ChangeError::NotChanged(database("change the password")(error));
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(failed)?;
        if only_administrator(&transaction)? != *administrator {
            return Err(ChangeError::UnexpectedAccounts);
        }
        let changed = transaction
            .execute(
                "UPDATE users SET password_hash = ?1 WHERE id = ?2",
                (password_hash, administrator.id),
            )
            .map_err(failed)?;
        if changed != 1 {
            return Err(ChangeError::UnexpectedAccounts);
        }
        transaction
            .commit()
            .map_err(|error| ChangeError::Uncertain(database("commit the password")(error)))?;
        self.empty_log().map_err(ChangeError::NotCheckpointed)
    }
}
