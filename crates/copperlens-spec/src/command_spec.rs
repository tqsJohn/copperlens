//! CommandSpec / ArgSpec / COMMAND_SPECS / META_SPECS。所有者：TASK-006
//!
//! CLI（clap）与 MCP（tools/list、tools/call）的单一事实源：命令名、MCP 工具名、参数名、类型、
//! 必填、默认值、取值范围与说明只在本文件登记一次；`schema` 模块由它投影 CLI schema 与 MCP
//! tools/list，`request` 模块按它校验 MCP 参数并组装 typed Request，bin crate 的 clap 定义由
//! `cli::tests::clap_matches_command_spec_1_to_1` 反射比对。
//!
//! 约定：CLI flag 恒为 `"--" + kebab(name)`；列表类型的 flag 可重复（`--layer a --layer b`），
//! MCP 中为字符串数组；`cli_only` 参数不出现在 MCP inputSchema 中。

/// 参数类型：决定 CLI 写法与 MCP JSON Schema 类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArgType {
    Path,
    PathList,
    String,
    StringList,
    Integer,
    Boolean,
    Enum,
    EnumList,
}

impl ArgType {
    /// schema 中的类型名。
    pub const fn as_str(self) -> &'static str {
        match self {
            ArgType::Path => "path",
            ArgType::PathList => "path[]",
            ArgType::String => "string",
            ArgType::StringList => "string[]",
            ArgType::Integer => "integer",
            ArgType::Boolean => "boolean",
            ArgType::Enum => "enum",
            ArgType::EnumList => "enum[]",
        }
    }

    /// 列表类型：CLI 中可重复，MCP 中为字符串数组。
    pub const fn is_list(self) -> bool {
        match self {
            ArgType::PathList | ArgType::StringList | ArgType::EnumList => true,
            ArgType::Path
            | ArgType::String
            | ArgType::Integer
            | ArgType::Boolean
            | ArgType::Enum => false,
        }
    }

    /// 取值受 enum_values 限制。
    pub const fn is_enum(self) -> bool {
        matches!(self, ArgType::Enum | ArgType::EnumList)
    }
}

/// 参数在 CLI 中的形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CliForm {
    /// 位置参数。
    Positional,
    /// `--<kebab(name)>` 形式的选项。
    Flag,
}

/// 一个参数的声明。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArgSpec {
    /// snake_case 参数名：clap id、MCP 属性名与 resolve_with 中的 arg 都用它。
    pub name: &'static str,
    pub cli: CliForm,
    pub arg_type: ArgType,
    pub required: bool,
    /// 默认值的 JSON 文本（如 `"100"`、`"\"top\""`、`"false"`）。
    pub default_json: Option<&'static str>,
    /// Enum / EnumList 的取值集合；其他类型为空。
    pub enum_values: &'static [&'static str],
    /// Integer 参数的闭区间 `[min, max]`。
    pub range: Option<(i64, i64)>,
    /// 英文说明，CLI 帮助、CLI schema 与 MCP inputSchema 共用。
    pub description: &'static str,
    /// 只在 CLI 中出现（MCP inputSchema 不含，MCP 传入时按未知参数拒绝）。
    pub cli_only: bool,
}

impl ArgSpec {
    /// CLI flag：`"--" + kebab(name)`；位置参数为 None。
    pub fn cli_flag(&self) -> Option<String> {
        match self.cli {
            CliForm::Positional => None,
            CliForm::Flag => Some(format!("--{}", self.name.replace('_', "-"))),
        }
    }
}

/// 一个 CLI 子命令（及其 MCP 工具）的声明。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandSpec {
    /// CLI 子命令名，也是输出信封的 command 字段。
    pub name: &'static str,
    /// MCP 工具名（`"pcb_" + name`）；只在 CLI 中提供的元命令为 None。
    pub mcp_tool_name: Option<&'static str>,
    /// 英文摘要，CLI 帮助、CLI schema 与 MCP 工具 description 共用。
    pub summary: &'static str,
    /// 参数，按 CLI 帮助与 MCP inputSchema 属性的顺序排列。
    pub args: &'static [ArgSpec],
    pub examples: &'static [&'static str],
}

impl CommandSpec {
    /// 按名称查找本命令的参数。
    pub fn arg(&self, name: &str) -> Option<&'static ArgSpec> {
        let args: &'static [ArgSpec] = self.args;
        args.iter().find(|arg| arg.name == name)
    }
}

const fn flag(name: &'static str, arg_type: ArgType, description: &'static str) -> ArgSpec {
    ArgSpec {
        name,
        cli: CliForm::Flag,
        arg_type,
        required: false,
        default_json: None,
        enum_values: &[],
        range: None,
        description,
        cli_only: false,
    }
}

pub const INPUTS: ArgSpec = ArgSpec {
    cli: CliForm::Positional,
    required: true,
    ..flag(
        "inputs",
        ArgType::PathList,
        "Files, directories or .zip archives that together form one fabrication package.",
    )
};

pub const JSON: ArgSpec = ArgSpec {
    default_json: Some("false"),
    cli_only: true,
    ..flag(
        "json",
        ArgType::Boolean,
        "Print the result as one line of compact JSON on stdout (the same envelope as the MCP tool \
         result; failures print {\"ok\":false,\"error_code\",\"message\",\"hint\"}). Without it the \
         envelope is printed indented.",
    )
};

pub const EXCELLON_FORMAT: ArgSpec = flag(
    "excellon_format",
    ArgType::StringList,
    "Per-file Excellon number format, as <file>=<metric|inch>[,<lz|tz>[,<int>:<dec>]] (lz / tz as \
     in the Excellon header, e.g. drill.drl=metric,tz,3:3); <file> is a files[].path reported by \
     inspect. Repeatable.",
);

pub const DRILL_PLATING: ArgSpec = flag(
    "drill_plating",
    ArgType::StringList,
    "Per-file drill plating, as <file>=<plated|non_plated>. Repeatable.",
);

pub const LAYER_ROLE: ArgSpec = flag(
    "layer_role",
    ArgType::StringList,
    "Per-file layer role, as <file>=<X2 .FileFunction value with ':' in place of ','> (e.g. \
     top.gbr=Copper:L1:Top). Repeatable.",
);

pub const GERBER_UNITS: ArgSpec = flag(
    "gerber_units",
    ArgType::StringList,
    "Per-file Gerber units, as <file>=<mm|inch>. Repeatable.",
);

pub const GERBER_FORMAT: ArgSpec = flag(
    "gerber_format",
    ArgType::StringList,
    "Per-file Gerber coordinate format, as <file>=<FS parameters as written in a Gerber file> \
     (e.g. top.gbr=LAX46Y46). Repeatable.",
);

pub const IMAGE_POLARITY: ArgSpec = flag(
    "image_polarity",
    ArgType::StringList,
    "Per-file Gerber image polarity, as <file>=<positive|negative>. Needed when the file has \
     %IPNEG*% or an Allegro header with Mode: Negative. Repeatable.",
);

pub const ARC_MODE: ArgSpec = flag(
    "arc_mode",
    ArgType::StringList,
    "Per-file Gerber arc quadrant mode, as <file>=<single|multi>. Repeatable.",
);

pub const REGION_FILL: ArgSpec = flag(
    "region_fill",
    ArgType::StringList,
    "Per-file handling of invalid Gerber regions (geom_region_* diagnostics), as \
     <file>=<nonzero|evenodd|skip>. Repeatable.",
);

/// 8 个按文件生效的消歧参数（值形如 `"<file>=<value>"`），inspect / query / measure / render /
/// audit / diff / annotate 都接受（diff 的 file 带侧前缀 `old:` / `new:`）；除 audit 的选择器（copper_weight、mask_color）外，诊断的
/// resolve_with 只能使用它们。
pub static FILE_OVERRIDE_ARGS: &[ArgSpec] = &[
    EXCELLON_FORMAT,
    DRILL_PLATING,
    LAYER_ROLE,
    GERBER_UNITS,
    GERBER_FORMAT,
    IMAGE_POLARITY,
    ARC_MODE,
    REGION_FILL,
];

/// measure --only 的取值，也是 MeasureKind 的 snake_case 名。
pub const MEASURE_KINDS: &[&str] = &["copper_area", "min_width", "min_spacing", "annular_ring"];

/// render / annotate --side 的取值。
pub const SIDES: &[&str] = &["top", "bottom"];

/// render / annotate 共用的输出与视图参数。
const OUT: ArgSpec = ArgSpec {
    required: true,
    ..flag(
        "out",
        ArgType::Path,
        "Output file; the extension .png or .pdf selects the format.",
    )
};

const SIDE: ArgSpec = ArgSpec {
    default_json: Some("\"top\""),
    enum_values: SIDES,
    ..flag(
        "side",
        ArgType::Enum,
        "Board side to view from; bottom is mirrored.",
    )
};

const DPI: ArgSpec = ArgSpec {
    default_json: Some("600"),
    range: Some((72, 2400)),
    ..flag(
        "dpi",
        ArgType::Integer,
        "Resolution in dots per inch (72 to 2400).",
    )
};

const BBOX: ArgSpec = flag(
    "bbox",
    ArgType::String,
    "Canvas: x0,y0,x1,y1 in integer nm with x0 < x1 and y0 < y1 (|value| <= 9007199254740991); \
     omitted = the board outline, or all graphics when there is no outline.",
);

const FORCE: ArgSpec = ArgSpec {
    default_json: Some("false"),
    cli_only: true,
    ..flag(
        "force",
        ArgType::Boolean,
        "Overwrite an existing output file (CLI only; the MCP tool never overwrites).",
    )
};

/// audit / annotate --checks 的取值，也是 AuditCheck 的 snake_case 名；声明顺序即输出顺序。
pub const AUDIT_CHECKS: &[&str] = &[
    "copper_spacing",
    "hole_to_copper",
    "copper_to_edge",
    "mask_bridge",
    "silk_over_pad",
    "acid_trap",
];

/// audit / annotate --profile 的取值（内置厂商 profile，ProfileId）。
pub const PROFILE_IDS: &[&str] = &["jlcpcb", "pcbway", "oshpark"];

/// audit / annotate --copper-weight 的取值（CopperWeight）。
pub const COPPER_WEIGHTS: &[&str] = &["1oz", "2oz"];

/// audit / annotate --mask-color 的取值（MaskColor）。
pub const MASK_COLORS: &[&str] = &["green", "red", "yellow", "blue", "purple", "black", "white"];

/// audit / annotate --edge-type 的取值（EdgeType）。
pub const EDGE_TYPES: &[&str] = &["routed", "vcut"];

const PROFILE: ArgSpec = ArgSpec {
    enum_values: PROFILE_IDS,
    ..flag(
        "profile",
        ArgType::Enum,
        "Built-in manufacturer profile to check against; every threshold cites its published \
         source. At least one of profile and profile_file is required.",
    )
};

const PROFILE_FILE: ArgSpec = flag(
    "profile_file",
    ArgType::Path,
    "Profile JSON file. With profile, its rules replace the built-in rules of the same check and \
     selectors and the others are added; alone, it must be a complete profile. At least one of \
     profile and profile_file is required.",
);

const COPPER_WEIGHT: ArgSpec = ArgSpec {
    enum_values: COPPER_WEIGHTS,
    ..flag(
        "copper_weight",
        ArgType::Enum,
        "Copper weight that selects rules; omitted = from the Gerber job file when every copper \
         layer is 35 um (1oz) or 70 um (2oz), otherwise unknown (rules that differ by copper \
         weight are compared as a set).",
    )
};

const MASK_COLOR: ArgSpec = ArgSpec {
    enum_values: MASK_COLORS,
    ..flag(
        "mask_color",
        ArgType::Enum,
        "Solder mask color that selects rules; omitted = from the Gerber job file when it names \
         one of these colors, otherwise unknown (rules that differ by color are compared as a \
         set).",
    )
};

const EDGE_TYPE: ArgSpec = ArgSpec {
    enum_values: EDGE_TYPES,
    ..flag(
        "edge_type",
        ArgType::Enum,
        "Board edge type that selects copper-to-edge rules; omitted = unknown (routed and vcut \
         rules are compared as a set).",
    )
};

const CHECKS: ArgSpec = ArgSpec {
    default_json: Some(
        "[\"copper_spacing\",\"hole_to_copper\",\"copper_to_edge\",\"mask_bridge\",\
         \"silk_over_pad\",\"acid_trap\"]",
    ),
    enum_values: AUDIT_CHECKS,
    ..flag(
        "checks",
        ArgType::EnumList,
        "Checks to run. Repeatable; omitted = all six.",
    )
};

const AUDIT_LAYER: ArgSpec = flag(
    "layer",
    ArgType::StringList,
    "Only audit these copper, solder mask and legend layers (files[].path as reported by \
     inspect); drill files and the board outline are always used. Repeatable; omitted = all \
     layers.",
);

/// 7 个原语，按 tools/list 的顺序。
pub static COMMAND_SPECS: &[CommandSpec] = &[
    CommandSpec {
        name: "inspect",
        mcp_tool_name: Some("pcb_inspect"),
        summary: "Inspect a PCB fabrication package (Gerber X2 / RS-274X, Excellon, Gerber job \
                  files, directories and .zip archives): files and formats, layer roles and \
                  stackup, board outline, holes and apertures. Ambiguities are reported as \
                  diagnostics with candidates and copyable resolve arguments; affected fields \
                  are null and status is \"blocked\". affected_outputs entries may contain a \
                  \"*\" segment that matches exactly one path segment; the fields actually \
                  blocked are those that are null in data. holes.counts_trusted is false when \
                  holes may be missing from the counts: an Excellon file has lines that cannot be \
                  counted or no M30, or a drill file is not read (ingest_suspected_drill); \
                  measure then blocks annular_ring. holes.total_slots is g85_slots plus routed_slots.",
        args: &[
            INPUTS,
            EXCELLON_FORMAT,
            DRILL_PLATING,
            LAYER_ROLE,
            GERBER_UNITS,
            GERBER_FORMAT,
            IMAGE_POLARITY,
            ARC_MODE,
            REGION_FILL,
            JSON,
        ],
        examples: &[
            "copperlens inspect board.zip --json",
            "copperlens inspect gerbers/ --excellon-format drill.drl=metric,tz,3:3 --json",
        ],
    },
    CommandSpec {
        name: "query",
        mcp_tool_name: Some("pcb_query"),
        summary: "List the graphical objects of a fabrication package (Gerber flashes, draws, \
                  arcs, regions; drill hits and slots) as rows, filtered by layer, role, \
                  bounding box, aperture and tool, and by X2 net, component, pin and aperture \
                  function, with cursor pagination. Files whose holes may be missing are listed in \
                  skipped_layers.",
        args: &[
            INPUTS,
            flag(
                "layer",
                ArgType::StringList,
                "Only rows of these layers (files[].path as reported by inspect). Repeatable; \
                 omitted = all layers.",
            ),
            flag(
                "role",
                ArgType::StringList,
                "Only rows of layers with these roles (layer role names as reported by \
                 inspect). Repeatable; omitted = all roles.",
            ),
            flag(
                "bbox",
                ArgType::String,
                "Only rows whose bounding box intersects this box (shared edges count): \
                 x0,y0,x1,y1 in integer nm with x0 < x1 and y0 < y1 (|value| <= \
                 9007199254740991).",
            ),
            flag(
                "aperture",
                ArgType::StringList,
                "Only Gerber rows drawn with these apertures, e.g. D10 (D10 and D010 are the \
                 same). Repeatable.",
            ),
            flag(
                "tool",
                ArgType::StringList,
                "Only drill rows of these tools, e.g. T01 (T1, T01 and T001 are the same). \
                 Repeatable.",
            ),
            flag(
                "net",
                ArgType::StringList,
                "Only rows whose net attribute (.N, any of its values) equals one of these names \
                 exactly (case-sensitive; \"\" and N/C are ordinary values). Excellon holes have \
                 no net and never match; such layers are listed in x2_unavailable_layers. \
                 Repeatable.",
            ),
            flag(
                "component",
                ArgType::StringList,
                "Only rows whose component reference (.C, or the reference of .P) equals one of \
                 these exactly. Repeatable.",
            ),
            flag(
                "pin",
                ArgType::StringList,
                "Only pad rows (.P): a value equal to the reference matches every pin of that \
                 component; a value equal to REFDES:PIN (reference and pin joined by ':') matches \
                 that pin. Repeatable.",
            ),
            flag(
                "aper_function",
                ArgType::StringList,
                "Only rows whose aperture function equals one of these exactly: the first field \
                 of .AperFunction for Gerber rows, the function field of the tool's XNC \
                 TA.AperFunction for drill rows (e.g. SMDPad, ViaDrill); for drill rows its \
                 plating field (Plated, NonPlated) also matches. Repeatable.",
            ),
            ArgSpec {
                default_json: Some("100"),
                range: Some((1, 1000)),
                ..flag(
                    "limit",
                    ArgType::Integer,
                    "Maximum number of rows in one page (1 to 1000).",
                )
            },
            flag(
                "cursor",
                ArgType::String,
                "Opaque cursor: the next_cursor of the previous page of the same query.",
            ),
            EXCELLON_FORMAT,
            DRILL_PLATING,
            LAYER_ROLE,
            GERBER_UNITS,
            GERBER_FORMAT,
            IMAGE_POLARITY,
            ARC_MODE,
            REGION_FILL,
            JSON,
        ],
        examples: &[
            "copperlens query board.zip --layer top.gbr --limit 50 --json",
            "copperlens query board.zip --bbox 0,0,10000000,5000000 --tool T01 --json",
            "copperlens query board.zip --net GND --json",
            "copperlens query board.zip --pin U1:1 --json",
        ],
    },
    CommandSpec {
        name: "measure",
        mcp_tool_name: Some("pcb_measure"),
        summary: "Measure every copper layer: copper area (mm2, 1 um2 resolution), minimum trace \
                  width, minimum spacing and annular ring (integer nm). Each result is an \
                  interval {value, lower, upper, bound_kind} with an uncertain flag; a result \
                  that does not apply is {\"not_applicable\": \"<reason>\"} (no_round_draws, \
                  fewer_than_two_islands, no_measured_holes); a result that cannot be \
                  determined is null and a diagnostic lists it in affected_outputs. When no \
                  layer is identified as copper, layers is empty and status is \"blocked\" \
                  (layer_copper_missing). Work is budgeted before computing: a layer whose \
                  estimated composition or area-certificate work exceeds the budget yields null \
                  for the affected fields with measure_work_budget_exceeded.",
        args: &[
            INPUTS,
            ArgSpec {
                default_json: Some(
                    "[\"copper_area\",\"min_width\",\"min_spacing\",\"annular_ring\"]",
                ),
                enum_values: MEASURE_KINDS,
                ..flag(
                    "only",
                    ArgType::EnumList,
                    "Measurements to compute. Repeatable; omitted = all four.",
                )
            },
            flag(
                "layer",
                ArgType::StringList,
                "Only these copper layers (files[].path as reported by inspect). Repeatable; \
                 omitted = all copper layers.",
            ),
            EXCELLON_FORMAT,
            DRILL_PLATING,
            LAYER_ROLE,
            GERBER_UNITS,
            GERBER_FORMAT,
            IMAGE_POLARITY,
            ARC_MODE,
            REGION_FILL,
            JSON,
        ],
        examples: &[
            "copperlens measure board.zip --json",
            "copperlens measure board.zip --only copper_area --layer top.gbr --json",
        ],
    },
    CommandSpec {
        name: "render",
        mcp_tool_name: Some("pcb_render"),
        summary: "Render the layers of one board side to a PNG or PDF file (the format follows \
                  the extension of out). An existing output file is never overwritten, except \
                  with the CLI-only --force.",
        args: &[
            INPUTS,
            OUT,
            flag(
                "layer",
                ArgType::StringList,
                "Only these layers (files[].path as reported by inspect). Repeatable; omitted = \
                 the layers seen from side.",
            ),
            SIDE,
            DPI,
            BBOX,
            FORCE,
            EXCELLON_FORMAT,
            DRILL_PLATING,
            LAYER_ROLE,
            GERBER_UNITS,
            GERBER_FORMAT,
            IMAGE_POLARITY,
            ARC_MODE,
            REGION_FILL,
            JSON,
        ],
        examples: &[
            "copperlens render board.zip --out board.png --json",
            "copperlens render board.zip --out bottom.pdf --side bottom --dpi 300 --json",
        ],
    },
    CommandSpec {
        name: "audit",
        mcp_tool_name: Some("pcb_audit"),
        summary: "Check a fabrication package against manufacturer rules (a built-in profile \
                  and / or a profile file): copper spacing, hole to copper, copper to board \
                  edge, solder mask bridges, silkscreen over pads and acid traps. Each finding \
                  compares the measured interval with the threshold and is pass, fail, \
                  uncertain, blocked or not_applicable; uncertain and blocked results carry \
                  their reasons and diagnostics. hole_to_copper never passes when holes may be \
                  missing (coverage_loss holes_may_be_missing; fails are kept) and is blocked \
                  when holes may be missing and none was read, or the profile has thresholds \
                  only for hole classes that were not read.",
        args: &[
            INPUTS,
            PROFILE,
            PROFILE_FILE,
            COPPER_WEIGHT,
            MASK_COLOR,
            EDGE_TYPE,
            CHECKS,
            AUDIT_LAYER,
            EXCELLON_FORMAT,
            DRILL_PLATING,
            LAYER_ROLE,
            GERBER_UNITS,
            GERBER_FORMAT,
            IMAGE_POLARITY,
            ARC_MODE,
            REGION_FILL,
            JSON,
        ],
        examples: &[
            "copperlens audit board.zip --profile jlcpcb --json",
            "copperlens audit board.zip --profile jlcpcb --copper-weight 1oz --checks \
             copper_spacing --json",
        ],
    },
    CommandSpec {
        name: "diff",
        mcp_tool_name: Some("pcb_diff"),
        summary: "Compare two revisions of a fabrication package: pairs layers by identity (role, \
                  copper index, drill plating and span), reports each copper layer's XOR area as \
                  an interval and object-level changes (added, removed, modified, resized, \
                  ambiguous groups) matched by X2 keys or exact geometry, with cursor \
                  pagination. Every path in the output is prefixed with old: or new:; per-file \
                  override arguments name files the same way (old:<path>=<value>). Each revision \
                  is expanded under its own package-level work budget, an explicit exception for \
                  diff only to the one-budget-per-command rule; the copper XOR stage is budgeted \
                  separately before any allocation. When either revision may be missing holes, no \
                  drill pool is compared.",
        args: &[
            ArgSpec {
                required: true,
                ..flag(
                    "old",
                    ArgType::PathList,
                    "Files, directories or .zip archives of the old revision. Repeatable.",
                )
            },
            ArgSpec {
                required: true,
                ..flag(
                    "new",
                    ArgType::PathList,
                    "Files, directories or .zip archives of the new revision. Repeatable.",
                )
            },
            flag(
                "pair",
                ArgType::StringList,
                "Explicit layer pairing, as old:<path>=new:<path> (files[].path of each \
                 revision). Repeatable.",
            ),
            flag(
                "align",
                ArgType::String,
                "Translation applied to the new revision before matching and XOR: dx,dy in \
                 integer nm (|value| <= 9007199254740991).",
            ),
            ArgSpec {
                default_json: Some("100"),
                range: Some((1, 1000)),
                ..flag(
                    "limit",
                    ArgType::Integer,
                    "Maximum number of rows in one page (1 to 1000).",
                )
            },
            flag(
                "cursor",
                ArgType::String,
                "Opaque cursor: the next_cursor of the previous page of the same query.",
            ),
            EXCELLON_FORMAT,
            DRILL_PLATING,
            LAYER_ROLE,
            GERBER_UNITS,
            GERBER_FORMAT,
            IMAGE_POLARITY,
            ARC_MODE,
            REGION_FILL,
            JSON,
        ],
        examples: &[
            "copperlens diff --old rev-a.zip --new rev-b.zip --json",
            "copperlens diff --old rev-a.zip --new rev-b.zip --pair \
             old:rev-a.zip!/top.gbr=new:rev-b.zip!/F_Cu.gbr --align 1000000,0 --json",
        ],
    },
    CommandSpec {
        name: "annotate",
        mcp_tool_name: Some("pcb_annotate"),
        summary: "Run audit and mark its fail and uncertain findings on a rendered image of one \
                  board side (PNG or PDF, the format follows the extension of out). An existing \
                  output file is never overwritten, except with the CLI-only --force.",
        args: &[
            INPUTS,
            OUT,
            PROFILE,
            PROFILE_FILE,
            COPPER_WEIGHT,
            MASK_COLOR,
            EDGE_TYPE,
            CHECKS,
            AUDIT_LAYER,
            SIDE,
            DPI,
            BBOX,
            FORCE,
            EXCELLON_FORMAT,
            DRILL_PLATING,
            LAYER_ROLE,
            GERBER_UNITS,
            GERBER_FORMAT,
            IMAGE_POLARITY,
            ARC_MODE,
            REGION_FILL,
            JSON,
        ],
        examples: &["copperlens annotate board.zip --profile jlcpcb --out review.png --json"],
    },
];

/// 只在 CLI 中提供的元命令。
pub static META_SPECS: &[CommandSpec] = &[
    CommandSpec {
        name: "doctor",
        mcp_tool_name: None,
        summary: "Report this build: copperlens and i_overlay versions, supported MCP protocol \
                  versions, commands and MCP tools.",
        args: &[JSON],
        examples: &["copperlens doctor --json"],
    },
    CommandSpec {
        name: "schema",
        mcp_tool_name: None,
        summary: "Print the CLI schema generated from the command specification: commands, \
                  arguments, exit codes and error codes.",
        args: &[JSON],
        examples: &["copperlens schema --json"],
    },
    CommandSpec {
        name: "mcp",
        mcp_tool_name: None,
        summary: "Serve the pcb_* tools over MCP stdio (newline-delimited JSON-RPC 2.0; protocol \
                  versions 2024-11-05 to 2025-11-25). Logs go to stderr.",
        args: &[],
        examples: &["copperlens mcp"],
    },
];

/// 全部 CLI 命令：7 个原语在前，元命令在后。
pub fn all_commands() -> impl Iterator<Item = &'static CommandSpec> {
    let primitives: &'static [CommandSpec] = COMMAND_SPECS;
    let meta: &'static [CommandSpec] = META_SPECS;
    primitives.iter().chain(meta)
}

/// 按 CLI 命令名查找（原语与元命令）。
pub fn find_command(name: &str) -> Option<&'static CommandSpec> {
    all_commands().find(|spec| spec.name == name)
}

/// 按 MCP 工具名查找；tools/list 与 tools/call 只经由它与 [`COMMAND_SPECS`] 认识工具名。
pub fn find_tool(mcp_name: &str) -> Option<&'static CommandSpec> {
    let primitives: &'static [CommandSpec] = COMMAND_SPECS;
    primitives
        .iter()
        .find(|spec| spec.mcp_tool_name == Some(mcp_name))
}
