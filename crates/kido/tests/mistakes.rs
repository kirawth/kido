//! What the compiler says about mistakes. After a change, run with `TRYBUILD=overwrite` and read the
//! new messages in `mistakes/*.stderr`.

#[test]
fn mistakes_are_explained() {
    trybuild::TestCases::new().compile_fail("tests/mistakes/*.rs");
}
