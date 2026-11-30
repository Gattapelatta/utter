//! Windows: who a process runs as, and a pipe only that user can open.
//!
//! Like `wire.rs`, this file is also compiled into the `utter-agent` binary (`#[path]`).

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_the_current_user() {
        assert_eq!(process_sid(std::process::id()).unwrap(), current_sid().unwrap());
    }

    #[test]
    fn a_process_that_is_not_there_is_an_error() {
        assert!(process_sid(u32::MAX).is_err());
    }

    #[test]
    fn the_pipe_lets_in_one_user() {
        assert_eq!(pipe_sddl("S-1-5-21-1"), "D:P(A;;GA;;;S-1-5-21-1)");
    }
}
