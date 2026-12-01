# Pydantic models

A model validates its input: `lax` marks a field that takes lax-mode conversions,
`columns` the column names a field takes where an alias renames it, `opaque` a field whose
validation names are not known statically, `allows_extra` a model that keeps undeclared
columns.

## Model configs

```python
from typing import Generic, TypeVar
from pydantic import BaseModel, ConfigDict
T = TypeVar('T')
class A(BaseModel):
    model_config = {'extra': 'allow', **base}
    a: int
class B(BaseModel):
    class Config:
        x.y = 1
        z: int = 1
    a: int
class C(BaseModel):
    model_config = ConfigDict(extra=EXTRA)
    a: int
class D(BaseModel, **opts):
    a: int
class E(BaseModel, Generic[T]):
    a: int
class F(BaseModel):
    model_config = {**base}
    a: int
class G(BaseModel):
    model_config = ConfigDict(extra=Extra.allow)
    a: int
class H(BaseModel, strict=True, extra='allow'):
    a: int
class I(BaseModel):
    model_config = ConfigDict(strict=True, extra='forbid')
    a: int
class J(BaseModel):
    class Config:
        strict = True
        extra = 'allow'
    a: int
# rows: A BaseModel allows_extra
# rows:   a: int lax
# rows: B BaseModel
# rows:   a: int lax
# rows: C BaseModel allows_extra
# rows:   a: int lax
# rows: D BaseModel allows_extra
# rows:   a: int lax
# rows: E BaseModel params=T
# rows:   a: int lax
# rows: F BaseModel allows_extra
# rows:   a: int lax
# rows: G BaseModel allows_extra
# rows:   a: int lax
# rows: H BaseModel allows_extra
# rows:   a: int
# rows: I BaseModel
# rows:   a: int
# rows: J BaseModel allows_extra
# rows:   a: int
```

## Strictness and fields

```python
from typing import Annotated
from pydantic import BaseModel, Field, Strict
class Row(BaseModel):
    a: Annotated[int, Strict(strict=False)]
    b: Annotated[int, Strict(flag)]
    c: int = Field(**opts)
    d: int = make()
    e: Annotated[int, Strict()]
    f: int = Field(strict=True)
    g: Annotated[int | None, 1]
# rows: Row BaseModel
# rows:   a: Annotated[int, Strict(strict=False)] -> int lax
# rows:   b: Annotated[int, Strict(flag)] -> int lax
# rows:   c: int lax
# rows:   d?: int lax
# rows:   e: Annotated[int, Strict()] -> int
# rows:   f: int
# rows:   g: Annotated[int | None, 1] -> int | None lax
```

```python
from typing import Annotated
from pydantic import BaseModel
class Row(BaseModel):
    a: Annotated[()]
# rows: Row BaseModel
# rows:   a: Annotated[()] -> ? lax
```

## Aliases

```python
from pydantic import AliasChoices, BaseModel, ConfigDict, Field
class Row(BaseModel):
    a: int = Field(alias='al')
    b: int = Field(validation_alias='va', alias='al2')
    c: int = Field(validation_alias=AliasChoices('x', 'y'))
    d: int = Field(alias=name)
class ByName(BaseModel):
    model_config = ConfigDict(populate_by_name=True)
    a: int = Field(alias='al')
class Generated(BaseModel):
    model_config = ConfigDict(alias_generator=to_camel)
    a_b: int
# rows: Row BaseModel
# rows:   a: int lax columns=al
# rows:   b: int lax columns=va
# rows:   c: int lax opaque columns=
# rows:   d: int lax opaque columns=
# rows: ByName BaseModel
# rows:   a: int lax columns=al,a
# rows: Generated BaseModel
# rows:   a_b: int lax opaque columns=
```

## Pydantic dataclasses

A `dataclass` decorator imported under another name is one too.

```python
import pydantic
from pydantic import ConfigDict
from pydantic.dataclasses import dataclass as pydantic_dataclass
@pydantic.dataclasses.dataclass
class A:
    a: int
@pydantic.dataclasses.dataclass(config=ConfigDict(strict=True))
class B:
    a: int
@pydantic_dataclass(config={'strict': True, 'extra': 'allow'})
class C:
    a: int
# rows: A dataclass
# rows:   a: int lax
# rows: B dataclass
# rows:   a: int
# rows: C dataclass
# rows:   a: int
```

## Pydantic's types

Each public type of `pydantic.types` and `pydantic.networks`, as a model reads it (its
input) and as a `TypedDict` does (what a type checker sees). Metadata, generic wrappers,
paths checked against the file system and functions are left unknown on purpose.

```python
import pydantic
from typing import TypedDict

class Model(pydantic.BaseModel):
    PositiveInt: pydantic.PositiveInt
    NegativeInt: pydantic.NegativeInt
    NonNegativeInt: pydantic.NonNegativeInt
    NonPositiveInt: pydantic.NonPositiveInt
    PositiveFloat: pydantic.PositiveFloat
    NegativeFloat: pydantic.NegativeFloat
    NonNegativeFloat: pydantic.NonNegativeFloat
    NonPositiveFloat: pydantic.NonPositiveFloat
    FiniteFloat: pydantic.FiniteFloat
    AwareDatetime: pydantic.AwareDatetime
    NaiveDatetime: pydantic.NaiveDatetime
    PastDatetime: pydantic.PastDatetime
    FutureDatetime: pydantic.FutureDatetime
    PastDate: pydantic.PastDate
    FutureDate: pydantic.FutureDate
    UUID1: pydantic.UUID1
    UUID4: pydantic.UUID4
    UUID8: pydantic.UUID8
    Base64Str: pydantic.Base64Str
    Base64UrlStr: pydantic.Base64UrlStr
    Base64Bytes: pydantic.Base64Bytes
    Base64UrlBytes: pydantic.Base64UrlBytes
    ByteSize: pydantic.ByteSize
    PaymentCardNumber: pydantic.PaymentCardNumber
    SecretStr: pydantic.SecretStr
    SecretBytes: pydantic.SecretBytes
    JsonValue: pydantic.JsonValue
    AnyUrl: pydantic.AnyUrl
    HttpUrl: pydantic.networks.HttpUrl
    PostgresDsn: pydantic.PostgresDsn
    EmailStr: pydantic.EmailStr
    NameEmail: pydantic.NameEmail
    IPvAnyAddress: pydantic.IPvAnyAddress
    IPvAnyNetwork: pydantic.IPvAnyNetwork
    IPvAnyInterface: pydantic.IPvAnyInterface
    conint: pydantic.conint(gt=1)
    confloat: pydantic.confloat()
    condecimal: pydantic.types.condecimal()
    constr: pydantic.constr()
    conbytes: pydantic.conbytes()
    condate: pydantic.condate()
    conlist: pydantic.conlist(int)
    Json: pydantic.Json
    JsonInt: pydantic.Json[int]
    StrictInt: pydantic.StrictInt
    StrictFloat: pydantic.StrictFloat
    StrictBool: pydantic.StrictBool
    StrictStr: pydantic.types.StrictStr
    StrictBytes: pydantic.StrictBytes
    FilePath: pydantic.FilePath
    ImportString: pydantic.ImportString
    Secret: pydantic.Secret
    conset: pydantic.conset(int)

class Row(TypedDict):
    PositiveInt: pydantic.PositiveInt
    FiniteFloat: pydantic.FiniteFloat
    AwareDatetime: pydantic.AwareDatetime
    PastDate: pydantic.PastDate
    UUID4: pydantic.UUID4
    Base64Str: pydantic.Base64Str
    Base64Bytes: pydantic.Base64Bytes
    ByteSize: pydantic.ByteSize
    PaymentCardNumber: pydantic.PaymentCardNumber
    SecretStr: pydantic.SecretStr
    JsonValue: pydantic.JsonValue
    AnyUrl: pydantic.AnyUrl
    EmailStr: pydantic.EmailStr
    NameEmail: pydantic.NameEmail
    IPvAnyAddress: pydantic.IPvAnyAddress
    conint: pydantic.conint()
    Json: pydantic.Json[int]
    StrictInt: pydantic.StrictInt
# rows: Model BaseModel
# rows:   PositiveInt: pydantic.PositiveInt -> int lax
# rows:   NegativeInt: pydantic.NegativeInt -> int lax
# rows:   NonNegativeInt: pydantic.NonNegativeInt -> int lax
# rows:   NonPositiveInt: pydantic.NonPositiveInt -> int lax
# rows:   PositiveFloat: pydantic.PositiveFloat -> float lax
# rows:   NegativeFloat: pydantic.NegativeFloat -> float lax
# rows:   NonNegativeFloat: pydantic.NonNegativeFloat -> float lax
# rows:   NonPositiveFloat: pydantic.NonPositiveFloat -> float lax
# rows:   FiniteFloat: pydantic.FiniteFloat -> float lax
# rows:   AwareDatetime: pydantic.AwareDatetime -> datetime.datetime lax
# rows:   NaiveDatetime: pydantic.NaiveDatetime -> datetime.datetime lax
# rows:   PastDatetime: pydantic.PastDatetime -> datetime.datetime lax
# rows:   FutureDatetime: pydantic.FutureDatetime -> datetime.datetime lax
# rows:   PastDate: pydantic.PastDate -> datetime.date lax
# rows:   FutureDate: pydantic.FutureDate -> datetime.date lax
# rows:   UUID1: pydantic.UUID1 -> uuid.UUID lax
# rows:   UUID4: pydantic.UUID4 -> uuid.UUID lax
# rows:   UUID8: pydantic.UUID8 -> uuid.UUID lax
# rows:   Base64Str: pydantic.Base64Str -> str | bytes lax
# rows:   Base64UrlStr: pydantic.Base64UrlStr -> str | bytes lax
# rows:   Base64Bytes: pydantic.Base64Bytes -> str | bytes lax
# rows:   Base64UrlBytes: pydantic.Base64UrlBytes -> str | bytes lax
# rows:   ByteSize: pydantic.ByteSize -> int | str lax
# rows:   PaymentCardNumber: pydantic.PaymentCardNumber -> str lax
# rows:   SecretStr: pydantic.SecretStr -> str | bytes lax
# rows:   SecretBytes: pydantic.SecretBytes -> str | bytes lax
# rows:   JsonValue: pydantic.JsonValue -> list[typing.Any] | dict[str, typing.Any] | str | bool | int | float | None lax
# rows:   AnyUrl: pydantic.AnyUrl -> str lax
# rows:   HttpUrl: pydantic.networks.HttpUrl -> str lax
# rows:   PostgresDsn: pydantic.PostgresDsn -> str lax
# rows:   EmailStr: pydantic.EmailStr -> str lax
# rows:   NameEmail: pydantic.NameEmail -> str lax
# rows:   IPvAnyAddress: pydantic.IPvAnyAddress -> ipaddress.IPv4Address | ipaddress.IPv6Address | str lax
# rows:   IPvAnyNetwork: pydantic.IPvAnyNetwork -> ipaddress.IPv4Network | ipaddress.IPv6Network | ipaddress.IPv4Address | ipaddress.IPv6Address | str lax
# rows:   IPvAnyInterface: pydantic.IPvAnyInterface -> ipaddress.IPv4Interface | ipaddress.IPv6Interface | ipaddress.IPv4Network | ipaddress.IPv6Network | ipaddress.IPv4Address | ipaddress.IPv6Address | str lax
# rows:   conint: pydantic.conint(gt=1) -> int lax
# rows:   confloat: pydantic.confloat() -> float lax
# rows:   condecimal: pydantic.types.condecimal() -> decimal.Decimal lax
# rows:   constr: pydantic.constr() -> str lax
# rows:   conbytes: pydantic.conbytes() -> bytes lax
# rows:   condate: pydantic.condate() -> datetime.date lax
# rows:   conlist: pydantic.conlist(int) -> list lax
# rows:   Json: pydantic.Json -> str | bytes lax
# rows:   JsonInt: pydantic.Json[int] -> str | bytes lax
# rows:   StrictInt: pydantic.StrictInt -> int
# rows:   StrictFloat: pydantic.StrictFloat -> float
# rows:   StrictBool: pydantic.StrictBool -> bool
# rows:   StrictStr: pydantic.types.StrictStr -> str
# rows:   StrictBytes: pydantic.StrictBytes -> bytes
# rows:   FilePath: pydantic.FilePath -> ? lax
# rows:   ImportString: pydantic.ImportString -> ? lax
# rows:   Secret: pydantic.Secret -> ? lax
# rows:   conset: pydantic.conset(int) -> ? lax
# rows: Row TypedDict
# rows:   PositiveInt: pydantic.PositiveInt -> int
# rows:   FiniteFloat: pydantic.FiniteFloat -> float
# rows:   AwareDatetime: pydantic.AwareDatetime -> datetime.datetime
# rows:   PastDate: pydantic.PastDate -> datetime.date
# rows:   UUID4: pydantic.UUID4 -> uuid.UUID
# rows:   Base64Str: pydantic.Base64Str -> str coerced=str | bytes
# rows:   Base64Bytes: pydantic.Base64Bytes -> bytes coerced=str | bytes
# rows:   ByteSize: pydantic.ByteSize coerced=int | str
# rows:   PaymentCardNumber: pydantic.PaymentCardNumber coerced=str
# rows:   SecretStr: pydantic.SecretStr coerced=str | bytes
# rows:   JsonValue: pydantic.JsonValue -> list[typing.Any] | dict[str, typing.Any] | str | bool | int | float | None
# rows:   AnyUrl: pydantic.AnyUrl coerced=str
# rows:   EmailStr: pydantic.EmailStr -> str
# rows:   NameEmail: pydantic.NameEmail coerced=str
# rows:   IPvAnyAddress: pydantic.IPvAnyAddress -> ipaddress.IPv4Address | ipaddress.IPv6Address coerced=ipaddress.IPv4Address | ipaddress.IPv6Address | str
# rows:   conint: pydantic.conint() -> int
# rows:   Json: pydantic.Json[int] -> ? coerced=str | bytes
# rows:   StrictInt: pydantic.StrictInt -> int
```
