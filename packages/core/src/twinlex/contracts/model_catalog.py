# generated — do not edit. Source: packages/contracts/schema/; regenerate with `npm run gen --workspace @twinlex/contracts`.

from __future__ import annotations

from pydantic import (
    BaseModel,
    ConfigDict,
    Field,
    StrictBool,
    StrictFloat,
    StrictInt,
    StrictStr,
)
from typing import Annotated, Literal


class ProviderField(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    name: StrictStr
    """
    Environment variable that carries the value (`TWINLEX_CUSTOM_API_KEY` for `other`, never `OPENAI_API_KEY`).
    """
    label: StrictStr
    secret: StrictBool
    """
    True for a key: never shown, logged or written to `settings.json`.
    """


class ModelInfo(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    id: StrictStr
    """
    Model name to use, `<prefix>/<name>`.
    """
    name: StrictStr
    """
    Name to show.
    """
    price_in: Annotated[StrictFloat | None, Field(ge=0.0)]
    """
    USD per million input tokens; null when unknown, and for plans.
    """
    price_out: Annotated[StrictFloat | None, Field(ge=0.0)]
    """
    USD per million output tokens; null when unknown, and for plans.
    """
    max_input_tokens: Annotated[StrictInt | None, Field(ge=0)]
    chat: StrictBool | None
    """
    True when the model can translate text, false when its name says it cannot (speech, image, embedding, guard...), null when unknown (live lists keep such models, the UI labels them).
    """


class ProviderInfo(BaseModel):
    model_config = ConfigDict(
        extra="allow",
    )
    id: StrictStr
    """
    Stable id used by `--provider` and the app's settings (`other` is the self-chosen endpoint).
    """
    label: StrictStr
    prefix: StrictStr
    """
    Model prefix: models of this provider are written `<prefix>/<name>`. The prefix alone decides who pays (`anthropic`: the API key, `claude`: the signed-in account).
    """
    auth: Literal["api_key", "account", "none"]
    """
    `api_key`: the variables in `fields`; `account`: a sign-in (`twinlex-gateway login <id>`), no variables; `none`: no key needed, though one can be given in `fields`.
    """
    billing: Literal["api", "plan"]
    """
    `plan`: calls use up a subscription and have no price of their own.
    """
    fields: list[ProviderField]
    """
    What the user fills in, in display order.
    """
    required_sets: list[list[StrictStr]]
    """
    Sets of variables: the provider is configured when every variable of any one set has a value. Empty when nothing is required.
    """
    needs_base_url: StrictBool
    default_model: StrictStr | None
    """
    Model suggested first; null when the user must choose one.
    """
    live: StrictBool
    """
    Whether `--live` works for this provider.
    """


class ModelCatalog(BaseModel):
    """
    The one stdout line of `twinlex catalog`, which is the answer of `twinlex-gateway catalog` unchanged: the provider table, plus the models of one provider when `--provider` is given (from the gateway's bundled list, or from the provider itself with `--live`). Rust forwards it unchanged to the interface.
    """

    model_config = ConfigDict(
        extra="allow",
    )
    providers: list[ProviderInfo]
    """
    Every provider and account the app offers, in display order.
    """
    provider: StrictStr | None
    """
    The provider the models belong to; null when no `--provider` was given.
    """
    models: list[ModelInfo] | None
    """
    Models of `provider`; null when no `--provider` was given.
    """
    source: Literal["registry", "live"] | None
    """
    `registry`: the gateway's bundled list (suggestions, fixed by its version); `live`: what the provider reports now. Null when no `--provider` was given.
    """
