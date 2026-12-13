use crate::{api::ApiError, db::RepoError};

pub fn refuse_busy_before_write(_error: RepoError, _operation: &str) -> ApiError {
    unimplemented!("map a busy error before a ledger write")
}
