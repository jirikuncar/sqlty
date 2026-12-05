use crate::common::*;
use sqlty_python::types::ty::*;

#[test]
fn rarer_types() {
    let new = Arc::new(NewType {
        name: "UserId".into(),
        module: "m".into(),
        supertype: Ty::Never,
    });
    assert!(Ty::NewType(Arc::clone(&new)).same(&Ty::NewType(new)));
    assert!(Ty::union([]).is_none());
    assert_eq!(
        Ty::literal([Lit::Bool(false)]).repr(),
        "typing.Literal[False]"
    );
    assert_eq!(Ty::Never.admits_none(), None);
}

#[test]
fn a_long_newtype_chain_drops_on_a_small_stack() {
    let dropped = std::thread::Builder::new()
        .stack_size(1 << 20)
        .spawn(|| {
            let mut chain = Ty::none();
            for link in 0..200_000 {
                chain = Ty::NewType(Arc::new(NewType {
                    name: format!("N{link}"),
                    module: "m".into(),
                    supertype: chain,
                }));
            }
            assert_eq!(chain.admits_none(), Some(true));
            let Ty::NewType(top) = &chain else {
                unreachable!()
            };
            let shared = top.supertype.clone();
            drop(chain);
            assert_eq!(shared.admits_none(), Some(true));
        })
        .map(std::thread::JoinHandle::join);
    assert!(matches!(dropped, Ok(Ok(()))));
}
