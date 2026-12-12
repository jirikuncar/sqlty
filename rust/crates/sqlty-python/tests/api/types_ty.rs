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
                panic!("the chain is a NewType")
            };
            let shared = top.supertype.clone();
            drop(chain);
            assert_eq!(shared.admits_none(), Some(true));
        })
        .map(std::thread::JoinHandle::join);
    assert!(matches!(dropped, Ok(Ok(()))));
}

#[test]
fn each_inferred_column_type_has_its_class() {
    let names = [
        "int",
        "str",
        "float",
        "bool",
        "bytes",
        "list",
        "dict",
        "datetime.date",
        "datetime.datetime",
        "datetime.time",
        "datetime.timedelta",
        "uuid.UUID",
        "decimal.Decimal",
        "typing.Any",
        "None",
        "ipaddress.IPv4Address",
        "ipaddress.IPv6Address",
        "ipaddress.IPv4Interface",
        "ipaddress.IPv6Interface",
        "ipaddress.IPv4Network",
        "ipaddress.IPv6Network",
    ];
    let builtins = builtins();
    assert!(names.iter().all(|name| builtins.column(name).is_some()));
    assert!(builtins.column("set").is_none());
}

#[test]
fn equal_types_and_the_promotions_a_subtype_takes() {
    let class = |name: &str| Ty::Class(Arc::clone(builtins().column(name).unwrap()));
    let (int, float, str) = (class("int"), class("float"), class("str"));
    assert!(Ty::Never.same(&Ty::Never));
    let union = Ty::Union(vec![int.clone(), str.clone()]);
    assert!(union.same(&Ty::Union(vec![str.clone(), int.clone()])));
    assert!(!union.same(&Ty::Union(vec![int.clone(), float.clone()])));
    assert_eq!(
        is_subtype(Some(&int), Some(&float), Promotions::Numeric),
        Some(true)
    );
    assert_eq!(
        is_subtype(Some(&str), Some(&float), Promotions::Numeric),
        Some(false)
    );
}
