"""Translate tangled Pascal (as produced from tex.web) into Rust.

Supports exactly the Pascal subset TeX uses. Anything else raises, so a
translation either succeeds faithfully or fails loudly.
"""

import re
import sys
from dataclasses import dataclass, field

RUST_KEYWORDS = {
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use",
    "where", "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final",
    "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
}

VARIANT_RECORDS = {"memoryword": "MemoryWord", "twohalves": "TwoHalves"}
RUNTIME_RECORDS = {**VARIANT_RECORDS, "fourquarters": "FourQuarters"}


def rust_ident(name):
    return name + "_" if name in RUST_KEYWORDS else name


# ---------------------------------------------------------------- lexer

TOKEN_RE = re.compile(
    r"""
    (?P<ws>\s+)
  | (?P<comment>\{[^}]*\})
  | (?P<real>\d+\.\d+(?:[eE][+-]?\d+)?)
  | (?P<num>\d+)
  | (?P<str>'(?:[^']|'')*')
  | (?P<id>[A-Za-z][A-Za-z0-9_]*)
  | (?P<sym>:=|<=|>=|<>|\.\.|[-+*/=<>()\[\],;:.^])
    """,
    re.VERBOSE,
)


def lex(text):
    tokens = []
    pos = 0
    while pos < len(text):
        m = TOKEN_RE.match(text, pos)
        if not m:
            raise SyntaxError(f"bad character at {pos}: {text[pos:pos + 30]!r}")
        pos = m.end()
        kind = m.lastgroup
        value = m.group()
        if kind in ("ws", "comment"):
            continue
        if kind == "id":
            tokens.append(("id", value.lower()))
        elif kind == "num":
            tokens.append(("num", int(value)))
        elif kind == "real":
            tokens.append(("real", float(value)))
        elif kind == "str":
            tokens.append(("str", value[1:-1].replace("''", "'")))
        else:
            tokens.append(("sym", value))
    tokens.append(("eof", None))
    return tokens


# ---------------------------------------------------------------- types


@dataclass(frozen=True)
class T:
    kind: str  # int real bool char str array record file
    lo: int = 0
    hi: int = 0
    elem: "T" = None
    name: str = ""
    fields: tuple = ()  # (name, T) for records
    file_kind: str = ""


INT = T("int", -(2**31), 2**31 - 1)
REAL = T("real")
BOOL = T("bool")
CHAR = T("char", 0, 255)
STR = T("str")


def field_type(rec, name):
    for fname, ftype in rec.fields:
        if fname == name:
            return ftype
    raise KeyError(f"record {rec.name} has no field {name}")


def storage_of(t):
    """Rust storage type for an array element or struct field."""
    if t.kind in ("int", "char"):
        if t.lo >= 0 and t.hi <= 255:
            return "u8"
        if t.lo >= 0 and t.hi <= 65535:
            return "u16"
        return "i32"
    if t.kind == "bool":
        return "bool"
    if t.kind == "real":
        return "f64"
    if t.kind == "record":
        return record_rust_name(t)
    if t.kind == "file":
        return "i32"
    if t.kind == "array":
        container = "DArr" if t.name == "dynamic" else "PArr"
        return f"{container}<{storage_of(t.elem)}>"
    raise TypeError(t)


def scalar_rust(t):
    """Rust type of a scalar variable, parameter or function result."""
    if t.kind in ("int", "char", "file"):
        return "i32"
    if t.kind == "bool":
        return "bool"
    if t.kind == "real":
        return "f64"
    return storage_of(t)


def record_rust_name(t):
    return RUNTIME_RECORDS.get(t.name) or "R" + t.name[:1].upper() + t.name[1:]


def default_value(t):
    if t.kind in ("int", "char", "file"):
        return "0"
    if t.kind == "bool":
        return "false"
    if t.kind == "real":
        return "0.0"
    if t.kind == "record":
        return f"{record_rust_name(t)}::default()"
    if t.kind == "array":
        elem_default = default_value(t.elem)
        if storage_of(t.elem) in ("u8", "u16"):
            elem_default = "0"
        if t.name == "dynamic":
            return f"DArr::new({elem_default})"
        return f"PArr::new({t.lo}, {t.hi}, {elem_default})"
    raise TypeError(t)


# ---------------------------------------------------------------- AST


@dataclass
class Routine:
    name: str
    params: list  # (name, T, is_var)
    result: T = None
    labels: list = field(default_factory=list)
    locals: list = field(default_factory=list)
    body: list = None  # statement list: [(labels, stmt)]
    extern: bool = False


# ---------------------------------------------------------------- parser


class Parser:
    def __init__(self, tokens):
        self.toks = tokens
        self.i = 0
        self.consts = {}
        self.types = {
            "integer": INT,
            "real": REAL,
            "boolean": BOOL,
            "char": CHAR,
            "longinteger": INT,
        }
        self.globals = []
        self.routines = {}
        self.order = []
        self.program_labels = []
        self.main = None

    def peek(self, k=0):
        return self.toks[self.i + k]

    def next(self):
        tok = self.toks[self.i]
        self.i += 1
        return tok

    def at(self, kind, value=None, k=0):
        tok = self.peek(k)
        return tok[0] == kind and (value is None or tok[1] == value)

    def at_kw(self, word, k=0):
        return self.at("id", word, k)

    def accept(self, kind, value=None):
        if self.at(kind, value):
            return self.next()
        return None

    def expect(self, kind, value=None):
        tok = self.next()
        if tok[0] != kind or (value is not None and tok[1] != value):
            context = " ".join(str(t[1]) for t in self.toks[self.i - 8:self.i + 8])
            raise SyntaxError(f"expected {kind} {value!r}, got {tok} near: {context}")
        return tok

    def ident(self):
        return self.expect("id")[1]

    # ---- program structure

    def program(self):
        self.expect("id", "program")
        self.ident()
        self.expect("sym", ";")
        self.program_labels = self.label_decl()
        self.const_decl()
        self.type_decl()
        self.globals = self.var_decl()
        while self.at_kw("procedure") or self.at_kw("function"):
            self.routine()
        self.main = self.compound()
        self.expect("sym", ".")

    def label_decl(self):
        labels = []
        if self.accept("id", "label"):
            labels.append(self.expect("num")[1])
            while self.accept("sym", ","):
                labels.append(self.expect("num")[1])
            self.expect("sym", ";")
        return labels

    def const_decl(self):
        if not self.accept("id", "const"):
            return
        while self.at("id") and self.at("sym", "=", 1):
            name = self.ident()
            self.expect("sym", "=")
            self.consts[name] = self.const_value()
            self.expect("sym", ";")

    def const_value(self):
        sign = 1
        if self.accept("sym", "-"):
            sign = -1
        tok = self.next()
        if tok[0] == "num":
            return sign * tok[1]
        if tok[0] == "real":
            return sign * tok[1]
        if tok[0] == "str":
            return tok[1] if len(tok[1]) != 1 else ("char", ord(tok[1]))
        if tok[0] == "id" and tok[1] in self.consts:
            return sign * self.consts[tok[1]]
        raise SyntaxError(f"bad constant {tok}")

    def const_int(self):
        value = self.const_value()
        if isinstance(value, tuple) and value[0] == "char":
            return value[1]
        if not isinstance(value, int):
            raise SyntaxError(f"expected integer constant, got {value!r}")
        return value

    def type_decl(self):
        if not self.accept("id", "type"):
            return
        while self.at("id") and self.at("sym", "=", 1):
            name = self.ident()
            self.expect("sym", "=")
            t = self.type_expr(name)
            if t.kind == "array" and t.name == "dynamic":
                t = INT
            self.types[name] = t
            self.expect("sym", ";")

    def type_expr(self, name=""):
        self.accept("id", "packed")
        if self.accept("sym", "^"):
            return T("array", 0, -1, elem=self.type_expr(), name="dynamic")
        if self.accept("id", "array"):
            self.expect("sym", "[")
            index = self.type_expr()
            self.expect("sym", "]")
            self.expect("id", "of")
            elem = self.type_expr()
            return T("array", index.lo, index.hi, elem=elem)
        if self.accept("id", "file"):
            self.expect("id", "of")
            elem = self.type_expr()
            if elem.kind == "char":
                file_kind = "alpha"
            elif elem.kind == "int" and elem.lo == 0 and elem.hi == 255:
                file_kind = "byte"
            elif elem.kind == "record" and elem.name == "memoryword":
                file_kind = "word"
            else:
                raise SyntaxError(f"unsupported file element {elem}")
            return T("file", file_kind=file_kind)
        if self.accept("id", "record"):
            fields = self.record_fields()
            self.expect("id", "end")
            return T("record", name=name, fields=tuple(fields))
        if self.at("id") and self.peek()[1] in self.types and not self.at("sym", "..", 1):
            return self.types[self.ident()]
        lo = self.const_int()
        self.expect("sym", "..")
        hi = self.const_int()
        return T("int", lo, hi)

    def record_fields(self):
        fields = []
        while self.at("id") and not self.at_kw("end") and not self.at_kw("case"):
            names = [self.ident()]
            while self.accept("sym", ","):
                names.append(self.ident())
            self.expect("sym", ":")
            ftype = self.type_expr()
            fields.extend((n, ftype) for n in names)
            if not self.accept("sym", ";"):
                break
        if self.accept("id", "case"):
            self.ident()
            self.expect("id", "of")
            while not self.at_kw("end"):
                self.const_int()
                self.expect("sym", ":")
                self.expect("sym", "(")
                fields.extend(self.record_fields())
                self.expect("sym", ")")
                self.accept("sym", ";")
        return fields

    def var_decl(self):
        variables = []
        if not self.accept("id", "var"):
            return variables
        while self.at("id") and (self.at("sym", ":", 1) or self.at("sym", ",", 1)):
            names = [self.ident()]
            while self.accept("sym", ","):
                names.append(self.ident())
            self.expect("sym", ":")
            vtype = self.type_expr()
            self.expect("sym", ";")
            variables.extend((n, vtype) for n in names)
        return variables

    def routine(self):
        is_function = self.next()[1] == "function"
        name = self.ident()
        params = []
        if self.accept("sym", "("):
            while True:
                is_var = bool(self.accept("id", "var"))
                names = [self.ident()]
                while self.accept("sym", ","):
                    names.append(self.ident())
                self.expect("sym", ":")
                ptype = self.type_expr()
                params.extend((n, ptype, is_var) for n in names)
                if not self.accept("sym", ";"):
                    break
            self.expect("sym", ")")
        result = None
        if is_function and self.accept("sym", ":"):
            result = self.type_expr()
        self.expect("sym", ";")
        if self.accept("id", "forward"):
            self.expect("sym", ";")
            self.routines[name] = Routine(name, params, result)
            return
        if name in self.routines:
            routine = self.routines[name]
        else:
            routine = Routine(name, params, result)
            self.routines[name] = routine
        self.order.append(name)
        routine.labels = self.label_decl()
        routine.locals = self.var_decl()
        routine.body = self.compound()
        self.expect("sym", ";")

    # ---- statements

    def compound(self):
        self.expect("id", "begin")
        stmts = self.stmt_list(("end",))
        self.expect("id", "end")
        return stmts

    def stmt_list(self, terminators):
        stmts = [self.labeled_stmt()]
        while self.accept("sym", ";"):
            stmts.append(self.labeled_stmt())
        if not any(self.at_kw(t) for t in terminators):
            raise SyntaxError(f"statement list ended at {self.peek()}")
        return [s for s in stmts if s != ([], ("empty",))]

    def labeled_stmt(self):
        labels = []
        while self.at("num") and self.at("sym", ":", 1):
            labels.append(self.next()[1])
            self.next()
        return labels, self.stmt()

    def single_stmt(self):
        labels, stmt = self.labeled_stmt()
        if labels:
            return ("block", [(labels, stmt)])
        return stmt

    def stmt(self):
        if self.at_kw("begin"):
            return ("block", self.compound())
        if self.accept("id", "if"):
            cond = self.expr()
            self.expect("id", "then")
            then = self.single_stmt()
            other = self.single_stmt() if self.accept("id", "else") else None
            return ("if", cond, then, other)
        if self.accept("id", "while"):
            cond = self.expr()
            self.expect("id", "do")
            return ("while", cond, self.single_stmt())
        if self.accept("id", "repeat"):
            body = self.stmt_list(("until",))
            self.expect("id", "until")
            return ("repeat", body, self.expr())
        if self.accept("id", "for"):
            var = self.ident()
            self.expect("sym", ":=")
            lo = self.expr()
            down = self.next()[1] == "downto"
            hi = self.expr()
            self.expect("id", "do")
            return ("for", var, lo, hi, down, self.single_stmt())
        if self.accept("id", "case"):
            return self.case_stmt()
        if self.accept("id", "goto"):
            return ("goto", self.expect("num")[1])
        if self.at("id") and not self.at_kw("end") and not self.at_kw("until") \
                and not self.at_kw("else"):
            target = self.variable()
            if self.accept("sym", ":="):
                return ("assign", target, self.expr())
            if target[0] == "id":
                return ("call", target[1], [])
            if target[0] == "call":
                return target
            raise SyntaxError(f"bad statement {target}")
        return ("empty",)

    def case_stmt(self):
        subject = self.expr()
        self.expect("id", "of")
        arms = []
        others = None
        while not self.at_kw("end"):
            if self.accept("id", "others"):
                self.expect("sym", ":")
                others = self.stmt_list(("end",))
                break
            values = [self.const_int()]
            while self.accept("sym", ","):
                values.append(self.const_int())
            self.expect("sym", ":")
            arms.append((values, self.single_stmt()))
            if not self.accept("sym", ";"):
                break
        self.expect("id", "end")
        return ("case", subject, arms, others)

    # ---- expressions

    def variable(self):
        name = self.ident()
        if self.at("sym", "("):
            return ("call", name, self.args())
        node = ("id", name)
        while True:
            if self.accept("sym", "["):
                indices = [self.expr()]
                while self.accept("sym", ","):
                    indices.append(self.expr())
                self.expect("sym", "]")
                for index in indices:
                    node = ("idx", node, index)
            elif self.at("sym", ".") and self.at("id", None, 1):
                self.next()
                node = ("fld", node, self.ident())
            elif self.accept("sym", "^"):
                node = ("deref", node)
            else:
                return node

    def args(self):
        self.expect("sym", "(")
        args = []
        while True:
            arg = self.expr()
            if self.accept("sym", ":"):
                arg = ("width", arg, self.expr())
            args.append(arg)
            if not self.accept("sym", ","):
                break
        self.expect("sym", ")")
        return args

    RELOPS = ("=", "<>", "<", "<=", ">", ">=")

    def expr(self):
        left = self.simple()
        if self.at("sym") and self.peek()[1] in self.RELOPS:
            op = self.next()[1]
            return ("bin", op, left, self.simple())
        return left

    def simple(self):
        if self.accept("sym", "-"):
            node = ("un", "-", self.term())
        else:
            self.accept("sym", "+")
            node = self.term()
        while True:
            if self.at("sym", "+") or self.at("sym", "-"):
                op = self.next()[1]
                node = ("bin", op, node, self.term())
            elif self.at_kw("or"):
                self.next()
                node = ("bin", "or", node, self.term())
            else:
                return node

    def term(self):
        node = self.factor()
        while True:
            if self.at("sym", "*") or self.at("sym", "/"):
                op = self.next()[1]
                node = ("bin", op, node, self.factor())
            elif self.at_kw("div") or self.at_kw("mod") or self.at_kw("and"):
                op = self.next()[1]
                node = ("bin", op, node, self.factor())
            else:
                return node

    def factor(self):
        tok = self.peek()
        if tok[0] == "num":
            self.next()
            return ("num", tok[1])
        if tok[0] == "real":
            self.next()
            return ("real", tok[1])
        if tok[0] == "str":
            self.next()
            if len(tok[1]) == 1:
                return ("chr", ord(tok[1]))
            return ("str", tok[1])
        if self.accept("sym", "("):
            node = self.expr()
            self.expect("sym", ")")
            return node
        if self.accept("id", "not"):
            return ("un", "not", self.factor())
        return self.variable()


# ---------------------------------------------------------------- code generation

BUILTIN_FUNCS = {"abs", "odd", "chr", "ord", "round", "trunc", "eof", "eoln", "erstat", "getc"}
BUILTIN_PROCS = {
    "read", "readln", "write", "writeln", "reset", "rewrite", "get", "put", "close",
    "break", "breakin", "secondsandmicros",
}


class NonLocalGoto(Exception):
    pass


class Gen:
    def __init__(self, parser, program_label_entry, externs=None, discover=False):
        self.p = parser
        self.externs = externs or {}
        self.unknown = {} if discover else None
        self.var_params = set()
        self.aliases = {}  # pointer variable -> arrays it is made to point at
        self.globals = dict(parser.globals)
        self.routine = None
        self.locals = {}
        self.label_stack = []  # [(set(labels), sm_id, {label: pc})]
        self.counter = 0
        self.program_label_entry = program_label_entry
        self.records = {}
        for t in list(parser.types.values()) + [v for _, v in parser.globals]:
            self.collect_records(t)

    def collect_records(self, t):
        if t.kind == "record" and t.name not in RUNTIME_RECORDS:
            self.records[t.name] = t
            for _, ftype in t.fields:
                self.collect_records(ftype)
        elif t.kind == "array":
            self.collect_records(t.elem)

    def fresh(self, prefix):
        self.counter += 1
        return f"{prefix}{self.counter}"

    # ---- name resolution

    def lookup(self, name):
        if name in self.locals:
            return ("local", self.locals[name])
        if self.routine and self.routine.result and name == self.routine.name:
            return ("result", self.routine.result)
        if name in self.globals:
            return ("global", self.globals[name])
        if name in self.p.consts:
            return ("const", self.p.consts[name])
        if name in self.p.routines:
            return ("routine", self.p.routines[name])
        if name in self.externs:
            return ("routine", self.externs[name])
        if self.unknown is not None:
            self.unknown.setdefault(name, set()).add(self.routine.name if self.routine else "main")
            return ("routine", Routine(name, None, INT, extern=True))
        raise NameError(name)

    def routine_named(self, name):
        if name in self.p.routines:
            return self.p.routines[name]
        how, info = self.lookup(name)
        if how != "routine":
            raise TypeError(f"{name} is called but is a {how}")
        return info

    # ---- expressions: return (code, T, has_call)

    def expr(self, e):
        kind = e[0]
        if kind == "num":
            return str(e[1]), INT, False
        if kind == "real":
            return repr(float(e[1])) + "f64", REAL, False
        if kind == "chr":
            return str(e[1]), CHAR, False
        if kind == "str":
            return rust_bytes(e[1]), STR, False
        if kind == "un":
            code, t, has_call = self.expr(e[2])
            if e[1] == "not":
                return f"!({self.coerce(code, t, BOOL)})", BOOL, has_call
            return f"-({code})", t, has_call
        if kind == "bin":
            return self.binary(e)
        if kind == "call":
            return self.call_expr(e[1], e[2])
        if kind == "id":
            if e[1] in ("true", "false") and e[1] not in self.locals:
                return e[1], BOOL, False
            how, info = self.lookup(e[1])
            if how == "routine":
                return self.call_expr(e[1], [])
            if how == "const":
                if isinstance(info, tuple):
                    return str(info[1]), CHAR, False
                if isinstance(info, str):
                    return const_name(e[1]), STR, False
                if isinstance(info, float):
                    return repr(info) + "f64", REAL, False
                return const_name(e[1]), INT, False
        return self.rvalue(e)

    def binary(self, e):
        op, left, right = e[1], e[2], e[3]
        lcode, lt, lcall = self.expr(left)
        rcode, rt, rcall = self.expr(right)
        has_call = lcall or rcall
        if op in ("and", "or"):
            sym = "&&" if op == "and" else "||"
            lcode = self.coerce(lcode, lt, BOOL)
            rcode = self.coerce(rcode, rt, BOOL)
            return f"({lcode} {sym} {rcode})", BOOL, has_call
        if (lt.kind == "bool") != (rt.kind == "bool"):
            lcode = self.coerce(lcode, lt, INT)
            rcode = self.coerce(rcode, rt, INT)
            lt = INT if lt.kind == "bool" else lt
            rt = INT if rt.kind == "bool" else rt
        is_real = lt.kind == "real" or rt.kind == "real" or op == "/"
        if is_real:
            if lt.kind != "real":
                lcode = f"({lcode} as f64)"
            if rt.kind != "real":
                rcode = f"({rcode} as f64)"
        if op in self.p.RELOPS:
            sym = {"=": "==", "<>": "!="}.get(op, op)
            return f"({lcode} {sym} {rcode})", BOOL, has_call
        if op == "div":
            return f"({lcode} / {rcode})", INT, has_call
        if op == "mod":
            return f"({lcode} % {rcode})", INT, has_call
        if op == "/":
            return f"({lcode} / {rcode})", REAL, has_call
        return f"({lcode} {op} {rcode})", REAL if is_real else INT, has_call

    def call_expr(self, name, args):
        if name in BUILTIN_FUNCS and name not in self.p.routines:
            return self.builtin_func(name, args)
        routine = self.routine_named(name)
        code, has_call = self.call_code(routine, args)
        return code, routine.result, True

    def call_code(self, routine, args):
        if routine.params is None:
            codes = [self.expr(a)[0] for a in args]
            return f"self.ext_{routine.name}({', '.join(codes)})", True
        if len(args) != len(routine.params):
            raise TypeError(f"{routine.name}: expected {len(routine.params)} args")
        arg_codes = []
        any_call = False
        for arg, (_, ptype, is_var) in zip(args, routine.params):
            if is_var and ptype.kind != "file":
                if arg[0] != "id" or self.lookup(arg[1])[0] != "local":
                    raise TypeError(f"var argument to {routine.name} must be a local variable")
                name = rust_ident(arg[1])
                arg_codes.append(name if arg[1] in self.var_params else f"&mut {name}")
                continue
            code, t, has_call = self.expr(arg)
            arg_codes.append(self.coerce(code, t, ptype))
            any_call = any_call or has_call
        method = f"self.ext_{routine.name}" if routine.extern else f"self.{rust_ident(routine.name)}"
        if any_call:
            temps = [self.fresh("a") for _ in arg_codes]
            lets = " ".join(f"let {t} = {c};" for t, c in zip(temps, arg_codes))
            return f"{{ {lets} {method}({', '.join(temps)}) }}", True
        return f"{method}({', '.join(arg_codes)})", any_call

    def condition(self, e):
        code, t, _ = self.expr(e)
        return self.coerce(code, t, BOOL)

    def coerce(self, code, from_t, to_t):
        """Convert between scalar kinds the way TeX Live's C translation does."""
        src, dst = from_t.kind, to_t.kind
        integral = ("int", "char")
        if dst == "real" and src != "real":
            return f"({code} as f64)"
        if dst in integral and src == "real":
            return f"(({code}) as i32)"
        if dst in integral and src == "bool":
            return f"(({code}) as i32)"
        if dst == "bool" and src in integral:
            return f"(({code}) != 0)"
        return code

    def builtin_func(self, name, args):
        code, t, has_call = self.expr(args[0])
        if name == "abs":
            return f"({code}).abs()", t, has_call
        if name == "odd":
            return f"(({code}) % 2 != 0)", BOOL, has_call
        if name == "chr":
            return code, CHAR, has_call
        if name == "ord":
            return code, INT, has_call
        if name == "round":
            if t.kind != "real":
                return code, INT, has_call
            return f"rt_round({code})", INT, has_call
        if name == "trunc":
            return f"(({code}).trunc() as i32)", INT, has_call
        if name == "getc":
            return f"self.rt_getc({code})", INT, True
        if name in ("eof", "eoln", "erstat"):
            return f"self.rt_{name}({code})", BOOL if name != "erstat" else INT, True
        raise NameError(name)

    # ---- variable access

    def access(self, e, write=False):
        """Resolve a variable reference.

        Returns (prefix_lets, base_code, type, variant_path). variant_path is a
        list of field names inside a MemoryWord/TwoHalves, accessed via methods.
        """
        kind = e[0]
        if kind == "id":
            how, info = self.lookup(e[1])
            if how == "local":
                if e[1] in self.var_params:
                    return [], f"(*{rust_ident(e[1])})", info, []
                return [], rust_ident(e[1]), info, []
            if how == "result":
                return [], "__result", info, []
            if how == "global":
                return [], f"self.{rust_ident(e[1])}", info, []
            if how == "routine" and info.params is None:
                return [], f"self.{rust_ident(e[1])}", INT, []
            raise NameError(f"{e[1]} is not a variable")
        if kind == "idx":
            lets, base, t, path = self.access(e[1], write)
            if path:
                raise TypeError("indexing inside a variant record")
            if t.kind != "array":
                raise TypeError(f"indexing non-array {e}")
            icode, _, has_call = self.expr(e[2])
            if has_call or (write and "self." in icode):
                temp = self.fresh("i")
                lets = lets + [f"let {temp} = {icode};"]
                icode = temp
            return lets, f"{base}[{icode}]", t.elem, []
        if kind == "fld":
            lets, base, t, path = self.access(e[1], write)
            if t.kind != "record":
                raise TypeError(f"field of non-record {e}")
            ftype = field_type(t, e[2])
            if t.name in VARIANT_RECORDS or path:
                return lets, base, ftype, path + [e[2]]
            return lets, f"{base}.{rust_ident(e[2])}", ftype, []
        if kind == "deref":
            lets, base, t, path = self.access(e[1])
            if t.kind != "file":
                raise TypeError("deref of non-file")
            elem = {"alpha": CHAR, "byte": T("int", 0, 255),
                    "word": self.p.types["memoryword"]}[t.file_kind]
            return lets, ("deref", t.file_kind, base), elem, []
        raise TypeError(f"not a variable: {e}")

    def rvalue(self, e):
        lets, base, t, path = self.access(e)
        if isinstance(base, tuple):
            _, file_kind, handle = base
            code = f"self.rt_fbuf_{file_kind}({handle})"
            if path:
                code += "." + "_".join(path) + "()"
        elif path:
            code = f"{base}.{'_'.join(path)}()"
        else:
            code = base
            if e[0] == "idx" and t.kind in ("int", "char") and storage_of(t) != "i32":
                code = f"({code} as i32)"
        has_call = bool(lets) or isinstance(base, tuple)
        if lets:
            code = "{ " + " ".join(lets) + f" {code} }}"
        return code, t, has_call

    def assign(self, target, value):
        if target[0] == "id":
            how, info = self.lookup(target[1])
            if how == "routine" and info.params is not None:
                raise TypeError(f"assignment to routine {target[1]}")
        lets, base, t, path = self.access(target, write=True)
        if value[0] == "call" and value[1] == "xreallocarray":
            size, _, _ = self.expr(value[2][2])
            return f"{{ let n = {size}; {base}.ensure_len(n + 1); }}"
        vcode, vt, vcall = self.expr(value)
        if t.kind == "array" and vt.kind == "str":
            return f"{base}.assign_str({vcode});"
        if t.kind == "array" and vt.kind == "array":
            if t.name == "dynamic" and vt.name == "dynamic" and target[0] == "id" and value[0] == "id":
                owners = self.aliases.setdefault(target[1], [])
                if value[1] not in owners:
                    owners.append(value[1])
                return f"self.alias_{target[1]}({owners.index(value[1])});"
            return f"{base}.clone_from(&{vcode});"
        if t.kind in ("int", "char", "real", "bool"):
            vcode = self.coerce(vcode, vt, t)
        out = []
        if vcall or lets or "self." in vcode:
            out.append(f"let __v = {vcode};")
            vcode = "__v"
        out = lets + out
        if isinstance(base, tuple):
            _, file_kind, handle = base
            if path:
                out.append(f"self.rt_fbuf_{file_kind}_mut({handle}).set_{'_'.join(path)}({vcode});")
            else:
                out.append(f"self.rt_set_fbuf_{file_kind}({handle}, {vcode});")
        elif path:
            out.append(f"{base}.set_{'_'.join(path)}({vcode});")
        else:
            storage = storage_of(t) if t.kind in ("int", "char") else None
            if target[0] == "idx" and storage in ("u8", "u16"):
                vcode = f"(({vcode}) as i32) as {storage}"
            out.append(f"{base} = {vcode};")
        if len(out) == 1:
            return out[0]
        return "{ " + " ".join(out) + " }"

    # ---- statements

    def stmt_list(self, stmts, indent):
        """Emit a statement list, turning it into a state machine if it has labels."""
        labels = [lab for labs, _ in stmts for lab in labs]
        pad = "    " * indent
        if not labels:
            return "".join(self.stmt(s, indent) for _, s in stmts)
        sm = self.fresh("sm")
        segments = [[]]
        pcs = {}
        for labs, s in stmts:
            if labs:
                segments.append([])
                for lab in labs:
                    pcs[lab] = len(segments) - 1
            segments[-1].append(s)
        self.label_stack.append((sm, pcs))
        out = [f"{pad}let mut pc_{sm}: i32 = 0;\n", f"{pad}'{sm}: loop {{\n",
               f"{pad}    match pc_{sm} {{\n"]
        for index, segment in enumerate(segments):
            out.append(f"{pad}        {index} => {{\n")
            for s in segment:
                out.append(self.stmt(s, indent + 3))
            if index + 1 < len(segments):
                out.append(f"{pad}            pc_{sm} = {index + 1};\n")
            else:
                out.append(f"{pad}            break '{sm};\n")
            out.append(f"{pad}        }}\n")
        out.append(f"{pad}        _ => unreachable!(),\n{pad}    }}\n{pad}}}\n")
        self.label_stack.pop()
        return "".join(out)

    def goto(self, label):
        for sm, pcs in reversed(self.label_stack):
            if label in pcs:
                return f"{{ pc_{sm} = {pcs[label]}; continue '{sm}; }}"
        if label == 10 and self.routine:
            return "return __result;" if self.routine.result else "return;"
        if label in self.program_label_entry:
            return f"std::panic::panic_any(JumpOut({label}))"
        raise NonLocalGoto(f"goto {label} in {self.routine.name if self.routine else 'main'}")

    def stmt(self, s, indent):
        pad = "    " * indent
        kind = s[0]
        if kind == "empty":
            return ""
        if kind == "block":
            return self.stmt_list(s[1], indent)
        if kind == "assign":
            return pad + self.assign(s[1], s[2]) + "\n"
        if kind == "goto":
            return pad + self.goto(s[1]) + "\n"
        if kind == "call":
            return pad + self.call_stmt(s[1], s[2]) + "\n"
        if kind == "if":
            cond = self.condition(s[1])
            out = f"{pad}if {cond} {{\n{self.stmt(s[2], indent + 1)}{pad}}}"
            if s[3] is not None:
                out += f" else {{\n{self.stmt(s[3], indent + 1)}{pad}}}"
            return out + "\n"
        if kind == "while":
            cond = self.condition(s[1])
            return f"{pad}while {cond} {{\n{self.stmt(s[2], indent + 1)}{pad}}}\n"
        if kind == "repeat":
            cond = self.condition(s[2])
            body = self.stmt_list(s[1], indent + 1)
            return f"{pad}loop {{\n{body}{pad}    if {cond} {{ break; }}\n{pad}}}\n"
        if kind == "for":
            return self.for_stmt(s, indent)
        if kind == "case":
            return self.case_stmt(s, indent)
        raise TypeError(s)

    def for_stmt(self, s, indent):
        pad = "    " * indent
        _, var, lo, hi, down, body = s
        lo_code, _, _ = self.expr(lo)
        hi_code, _, _ = self.expr(hi)
        target = self.access(("id", var))[1]
        lp = self.fresh("for")
        cmp, step = (">=", "-=") if down else ("<=", "+=")
        return (
            f"{pad}{{\n{pad}    let lo_{lp}: i32 = {lo_code};\n"
            f"{pad}    let hi_{lp}: i32 = {hi_code};\n"
            f"{pad}    if lo_{lp} {cmp} hi_{lp} {{\n"
            f"{pad}        {target} = lo_{lp};\n"
            f"{pad}        '{lp}: loop {{\n"
            f"{self.stmt(body, indent + 3)}"
            f"{pad}            if {target} == hi_{lp} {{ break '{lp}; }}\n"
            f"{pad}            {target} {step} 1;\n"
            f"{pad}        }}\n{pad}    }}\n{pad}}}\n"
        )

    def case_stmt(self, s, indent):
        entry_labels = {}
        for index, (_, body) in enumerate(s[2]):
            if body[0] == "block" and body[1] and body[1][0][0]:
                for label in body[1][0][0]:
                    entry_labels[label] = index
        if entry_labels:
            return self.case_with_entry_labels(s, indent, entry_labels)
        pad = "    " * indent
        subject, _, _ = self.expr(s[1])
        out = [f"{pad}match {subject} {{\n"]
        for values, body in s[2]:
            pattern = " | ".join(str(v) for v in values)
            out.append(f"{pad}    {pattern} => {{\n{self.stmt(body, indent + 2)}{pad}    }}\n")
        if s[3] is not None:
            out.append(f"{pad}    _ => {{\n{self.stmt_list(s[3], indent + 2)}{pad}    }}\n")
        else:
            out.append(f"{pad}    _ => {{}}\n")
        out.append(f"{pad}}}\n")
        return "".join(out)

    def case_with_entry_labels(self, s, indent, entry_labels):
        """A case whose arms are goto targets from sibling arms (pdfTeX does this)."""
        pad = "    " * indent
        subject, _, _ = self.expr(s[1])
        sm = self.fresh("cs")
        arms = s[2]
        others_index = len(arms)
        selector = [f"{pad}let mut pc_{sm}: i32 = match {subject} {{\n"]
        for index, (values, _) in enumerate(arms):
            selector.append(f"{pad}    {' | '.join(str(v) for v in values)} => {index},\n")
        selector.append(f"{pad}    _ => {others_index},\n{pad}}};\n")
        self.label_stack.append((sm, entry_labels))
        out = selector + [f"{pad}'{sm}: loop {{\n{pad}    match pc_{sm} {{\n"]
        for index, (_, body) in enumerate(arms):
            out.append(f"{pad}        {index} => {{\n{self.stmt(body, indent + 3)}{pad}        }}\n")
        if s[3] is not None:
            out.append(f"{pad}        _ => {{\n{self.stmt_list(s[3], indent + 3)}{pad}        }}\n")
        else:
            out.append(f"{pad}        _ => {{}}\n")
        out.append(f"{pad}    }}\n{pad}    break '{sm};\n{pad}}}\n")
        self.label_stack.pop()
        return "".join(out)

    def call_stmt(self, name, args):
        if name in BUILTIN_PROCS and name not in self.p.routines:
            return self.builtin_proc(name, args)
        routine = self.routine_named(name)
        code, _ = self.call_code(routine, args)
        return f"{code};"

    def file_arg(self, arg):
        code, t, _ = self.expr(arg)
        if t.kind != "file":
            raise TypeError(f"expected file, got {t}")
        return code, t.file_kind

    def builtin_proc(self, name, args):
        if name in ("write", "writeln"):
            handle, file_kind = self.file_arg(args[0])
            parts = []
            for arg in args[1:]:
                width = "0"
                if arg[0] == "width":
                    width = self.expr(arg[2])[0]
                    arg = arg[1]
                code, t, _ = self.expr(arg)
                if file_kind == "byte":
                    parts.append(f"self.rt_write_byte({handle}, {code});")
                elif t.kind == "str":
                    parts.append(f"self.rt_write_str({handle}, {code});")
                elif t.kind == "char":
                    parts.append(f"self.rt_write_char({handle}, {code});")
                elif t.kind == "int":
                    parts.append(f"self.rt_write_int({handle}, {code}, {width});")
                else:
                    raise TypeError(f"cannot write {t}")
            if name == "writeln":
                parts.append(f"self.rt_writeln({handle});")
            return " ".join(parts)
        if name in ("read", "readln"):
            handle, _ = self.file_arg(args[0])
            parts = []
            for arg in args[1:]:
                lets, base, t, path = self.access(arg)
                if lets or path or isinstance(base, tuple):
                    raise TypeError("complex read target")
                parts.append(f"{base} = self.rt_read_char({handle});")
            if name == "readln":
                parts.append(f"self.rt_readln({handle});")
            return " ".join(parts)
        if name in ("reset", "rewrite"):
            handle, _ = self.file_arg(args[0])
            fname, ft, _ = self.expr(args[1])
            if ft.kind == "array":
                fname = f"&{fname}.to_bytes()"
            mode, _, _ = self.expr(args[2])
            return f"self.rt_{name}({handle}, {fname}, {mode});"
        if name == "secondsandmicros":
            targets = [self.access(a, write=True)[1] for a in args]
            return (f"{{ let (__s, __m) = self.rt_seconds_and_micros(); "
                    f"{targets[0]} = __s; {targets[1]} = __m; }}")
        if name == "breakin":
            handle, _ = self.file_arg(args[0])
            return f"self.rt_breakin({handle});"
        handle, _ = self.file_arg(args[0])
        return f"self.rt_{name}({handle});"

    # ---- top level

    def routine_code(self, routine):
        self.routine = routine
        self.locals = {name: t for name, t, _ in routine.params}
        self.var_params = {n for n, t, is_var in routine.params if is_var and t.kind != "file"}
        self.locals.update(dict(routine.locals))
        params = ", ".join(
            f"{rust_ident(n)}: &mut {scalar_rust(t)}" if n in self.var_params
            else f"mut {rust_ident(n)}: {scalar_rust(t)}"
            for n, t, _ in routine.params
        )
        ret = f" -> {scalar_rust(routine.result)}" if routine.result else ""
        out = [f"    pub fn {rust_ident(routine.name)}(&mut self{', ' if params else ''}{params}){ret} {{\n"]
        for name, t in routine.locals:
            out.append(f"        let mut {rust_ident(name)}: {scalar_rust(t)} = {default_value(t)};\n")
        if routine.result:
            out.append(f"        let mut __result: {scalar_rust(routine.result)} = "
                       f"{default_value(routine.result)};\n")
        out.append(self.stmt_list(routine.body, 2))
        if routine.result:
            out.append("        __result\n")
        out.append("    }\n\n")
        self.routine = None
        self.locals = {}
        self.var_params = set()
        return "".join(out)

    def main_code(self):
        """The main program, enterable at the program-level labels."""
        body = self.p.main
        labels = [lab for labs, _ in body for lab in labs]
        if not labels:
            raise TypeError("main body without labels")
        code = self.stmt_list(body, 2)
        sm = re.search(r"let mut pc_(sm\d+): i32 = 0;", code).group(1)
        code = code.replace(f"let mut pc_{sm}: i32 = 0;", f"let mut pc_{sm}: i32 = entry;", 1)
        entries = {}
        for _, pcs in [(None, self.last_pcs(body))]:
            entries = pcs
        match_arms = "".join(f"            {lab} => {pc},\n" for lab, pc in entries.items())
        return (
            "    pub fn main_body(&mut self, entry: i32) {\n"
            f"{code}"
            "    }\n\n"
            "    pub fn label_entry(label: i32) -> i32 {\n"
            "        match label {\n"
            f"{match_arms}"
            "            _ => panic!(\"unknown program label\"),\n"
            "        }\n"
            "    }\n\n"
        )

    def last_pcs(self, stmts):
        pcs = {}
        segment = 0
        for labs, _ in stmts:
            if labs:
                segment += 1
                for lab in labs:
                    pcs[lab] = segment
        return pcs

    def record_defs(self):
        out = []
        for name, rec in self.records.items():
            rust_name = record_rust_name(rec)
            out.append("#[derive(Clone, Copy, Default, Debug, PartialEq)]\n")
            out.append(f"pub struct {rust_name} {{\n")
            for fname, ftype in rec.fields:
                out.append(f"    pub {rust_ident(fname)}: {field_storage(ftype)},\n")
            out.append("}\n\n")
        return "".join(out)

    def struct_def(self):
        out = ["#[derive(Clone)]\npub struct Tex {\n    pub rt: Runtime,\n"]
        for name, t in self.p.globals:
            out.append(f"    pub {rust_ident(name)}: {field_storage(t)},\n")
        out.append("}\n\n")
        out.append("impl Tex {\n    pub fn new(rt: Runtime) -> Self {\n")
        out.append("        let mut tex = Tex {\n            rt,\n")
        for name, t in self.p.globals:
            out.append(f"            {rust_ident(name)}: {default_value(t)},\n")
        out.append("        };\n")
        for name, t in self.p.globals:
            if t.kind == "file":
                out.append(f"        tex.{rust_ident(name)} = tex.rt.new_file(FileKind::{t.file_kind.capitalize()});\n")
            elif t.kind == "array" and t.elem.kind == "file":
                kind = t.elem.file_kind.capitalize()
                out.append(f"        for i in {t.lo}..={t.hi} {{ tex.{rust_ident(name)}[i] = "
                           f"tex.rt.new_file(FileKind::{kind}); }}\n")
        out.append("        tex\n    }\n}\n\n")
        return "".join(out)

    def consts_code(self):
        out = []
        for name, value in self.p.consts.items():
            if isinstance(value, tuple):
                out.append(f"pub const {const_name(name)}: i32 = {value[1]};\n")
            elif isinstance(value, str):
                out.append(f"pub const {const_name(name)}: &[u8] = {rust_bytes(value)};\n")
            elif isinstance(value, float):
                out.append(f"pub const {const_name(name)}: f64 = {value!r};\n")
            else:
                out.append(f"pub const {const_name(name)}: i32 = {value};\n")
        return "".join(out) + "\n"

    def alias_code(self):
        """Pointer aliasing between dynamic arrays, modelled by moving the
        pointed-to array into the pointer variable and back again."""
        out = []
        for alias, owners in self.aliases.items():
            arms_back = "".join(
                f"            {k} => {{ cur.ensure_len(self.{rust_ident(o)}.v.len() as i32); self.{rust_ident(o)} = cur; }}\n"
                for k, o in enumerate(owners))
            arms_take = "".join(
                f"            {k} => std::mem::take(&mut self.{rust_ident(o)}),\n"
                for k, o in enumerate(owners))
            out.append(
                f"    fn alias_{alias}(&mut self, target: i32) {{\n"
                f"        let mut cur = std::mem::take(&mut self.{rust_ident(alias)});\n"
                f"        match self.alias_owner_{alias} {{\n{arms_back}            _ => {{}}\n        }}\n"
                f"        self.{rust_ident(alias)} = match target {{\n{arms_take}            _ => unreachable!(),\n        }};\n"
                f"        self.alias_owner_{alias} = target;\n"
                f"    }}\n\n")
        return "".join(out)

    def generate(self):
        routines = [self.routine_code(self.p.routines[name]) for name in self.p.order]
        main = self.main_code()
        for alias in self.aliases:
            self.p.globals.append((f"alias_owner_{alias}", INT))
        out = [
            "// Generated by engine/web2rs/pas2rs.py from tangled WEB sources. Do not edit.\n",
            "#![allow(unused_mut, unused_variables, unused_assignments, unused_parens, unused_labels,\n",
            "         unreachable_code, unreachable_patterns, while_true, dead_code, non_snake_case, non_upper_case_globals,\n",
            "         clippy::all)]\n\n",
            "use crate::runtime::*;\n\n",
            self.consts_code(),
            self.record_defs(),
            self.struct_def(),
            "impl Tex {\n",
        ]
        out.extend(routines)
        out.append(main)
        out.append(self.alias_code())
        out.append("}\n")
        return "".join(out)


def field_storage(t):
    if t.kind in ("int", "char", "file"):
        return "i32"
    return storage_of(t)


def const_name(name):
    return name.upper()


def rust_bytes(s):
    escaped = "".join(
        ch if 32 <= ord(ch) < 127 and ch not in '"\\' else f"\\x{ord(ch):02x}" for ch in s
    )
    return f'b"{escaped}"'


def load_externs():
    from externs import SIGNATURES
    codes = {"i": INT, "b": BOOL, "s": STR}
    return {
        name: Routine(name, [(f"a{k}", codes[c], False) for k, c in enumerate(params)],
                      codes[result] if result else None, extern=True)
        for name, (params, result) in SIGNATURES.items()
    }


def main():
    discover = "--discover" in sys.argv
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    src, dst = args[0], args[1]
    with open(src, encoding="latin-1") as f:
        text = f.read()
    parser = Parser(lex(text))
    parser.program()
    gen = Gen(parser, set(parser.program_labels), externs=load_externs(), discover=discover)
    code = gen.generate()
    if gen.unknown:
        for name, users in sorted(gen.unknown.items()):
            print(f"{name}: {', '.join(sorted(users))}")
        sys.exit(1)
    with open(dst, "w") as f:
        f.write(code)
    print(f"{len(parser.order)} routines, {len(parser.globals)} globals -> {dst}")


if __name__ == "__main__":
    main()
