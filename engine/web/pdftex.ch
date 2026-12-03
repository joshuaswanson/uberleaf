Production table sizes, roughly those of TeX Live's texmf.cnf.
@x
@!mem_max=30000; {greatest index in \TeX's internal |mem| array;
@y
@!mem_max=5000000; {greatest index in \TeX's internal |mem| array;
@z
@x
@!buf_size=500; {maximum number of characters simultaneously present in
@y
@!buf_size=200000; {maximum number of characters simultaneously present in
@z
@x
@!error_line=72; {width of context lines on terminal error messages}
@!half_error_line=42; {width of first lines of contexts in terminal
@y
@!error_line=79; {width of context lines on terminal error messages}
@!half_error_line=50; {width of first lines of contexts in terminal
@z
@x
@!stack_size=200; {maximum number of simultaneous input sources}
@!max_in_open=6; {maximum number of input files and error insertions that
@y
@!stack_size=10000; {maximum number of simultaneous input sources}
@!max_in_open=15; {maximum number of input files and error insertions that
@z
@x
@!font_max=75; {maximum internal font number; must not exceed |max_quarterword|
@y
@!font_max=9000; {maximum internal font number; must not exceed |max_quarterword|
@z
@x
@!font_mem_size=20000; {number of words of |font_info| for all fonts}
@!param_size=60; {maximum number of simultaneous macro parameters}
@!nest_size=40; {maximum number of semantic levels simultaneously active}
@!max_strings=3000; {maximum number of strings; must not exceed |max_halfword|}
@!string_vacancies=8000; {the minimum number of characters that should be
@y
@!font_mem_size=8000000; {number of words of |font_info| for all fonts}
@!param_size=10000; {maximum number of simultaneous macro parameters}
@!nest_size=500; {maximum number of semantic levels simultaneously active}
@!max_strings=500000; {maximum number of strings; must not exceed |max_halfword|}
@!string_vacancies=90000; {the minimum number of characters that should be
@z
@x
@!pool_size=32000; {maximum number of characters in strings, including all
@y
@!pool_size=6250000; {maximum number of characters in strings, including all
@z
@x
@!save_size=600; {space for saving values outside of current group; must be
@y
@!save_size=100000; {space for saving values outside of current group; must be
@z
@x
@!trie_size=8000; {space for hyphenation patterns; should be larger for
@y
@!trie_size=1000000; {space for hyphenation patterns; should be larger for
@z
@x
@!trie_op_size=500; {space for ``opcodes'' in the hyphenation patterns}
@!dvi_buf_size=800; {size of the output buffer; must be a multiple of 8}
@!file_name_size=40; {file names shouldn't be longer than this}
@y
@!trie_op_size=35111; {space for ``opcodes'' in the hyphenation patterns}
@!dvi_buf_size=16384; {size of the output buffer; must be a multiple of 8}
@!file_name_size=1024; {file names shouldn't be longer than this}
@z
@x
@d mem_top==30000 {largest index in the |mem| array dumped by \.{INITEX};
@y
@d mem_top==5000000 {largest index in the |mem| array dumped by \.{INITEX};
@z
@x
@d hash_size=2100 {maximum number of control sequences; it should be at most
@y
@d hash_size=100000 {maximum number of control sequences; it should be at most
@z
@x
@d hash_prime=1777 {a prime number equal to about 85\pct! of |hash_size|}
@d hyph_size=307 {another prime; the number of \.{\\hyphenation} exceptions}
@y
@d hash_prime=85009 {a prime number equal to about 85\pct! of |hash_size|}
@d hyph_size=8191 {another prime; the number of \.{\\hyphenation} exceptions}
@z

Expansion depth limit, which pdfTeX expects from TeX Live's tex.ch.
@x
@!interaction:batch_mode..error_stop_mode; {current level of interaction}

@ @<Set init...@>=interaction:=error_stop_mode;
@y
@!interaction:batch_mode..error_stop_mode; {current level of interaction}
@!expand_depth:integer; {limits recursive calls to |expand| and \.{\\numexpr}}
@!expand_depth_count:integer;

@ @<Set init...@>=interaction:=error_stop_mode;
expand_depth:=10000; expand_depth_count:=0;
@z

@x
@d max_quarterword=255 {largest allowable value in a |quarterword|}
@d min_halfword==0 {smallest allowable value in a |halfword|}
@d max_halfword==65535 {largest allowable value in a |halfword|}
@y
@d max_quarterword=@"FFFF {largest allowable value in a |quarterword|}
@d min_halfword==0 {smallest allowable value in a |halfword|}
@d max_halfword==@"FFFFFFF {largest allowable value in a |halfword|}
@z

@x
@d char_info(#)==font_info[char_base[#]+char_info_end
@y
@d char_info(#)==font_info[char_base[#]+char_info_end
@d orig_char_info_end(#)==#].qqqq
@d orig_char_info(#)==font_info[char_base[#]+orig_char_info_end
@z

PK bitmap fonts are not supported, so kpathsea needs no program setup.
@x
if pdf_pk_mode <> null then begin
    kpse_init_prog('PDFTEX', fixed_pk_resolution,
                   make_cstring(tokens_to_string(pdf_pk_mode)), nil);
    flush_string;
end else
    kpse_init_prog('PDFTEX', fixed_pk_resolution, nil, nil);
kpse_set_program_enabled (kpse_pk_format, 1, kpse_src_compile);
@y
@z
