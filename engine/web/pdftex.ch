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

Input and output are 8-bit clean, as in TeX Live.
@x
for i:=0 to @'37 do xchr[i]:=' ';
for i:=@'177 to @'377 do xchr[i]:=' ';
@y
for i:=0 to @'37 do xchr[i]:=chr(i);
for i:=@'177 to @'377 do xchr[i]:=chr(i);
@z
@x
for i:=first_text_char to last_text_char do xord[chr(i)]:=invalid_code;
for i:=@'200 to @'377 do xord[xchr[i]]:=i;
for i:=0 to @'176 do xord[xchr[i]]:=i;
@y
for i:=first_text_char to last_text_char do xord[chr(i)]:=i;
@z

Expansion depth limit, which pdfTeX expects from TeX Live's tex.ch.
@x
@!interaction:batch_mode..error_stop_mode; {current level of interaction}

@ @<Set init...@>=interaction:=error_stop_mode;
@y
@!interaction:batch_mode..error_stop_mode; {current level of interaction}
@!expand_depth:integer; {limits recursive calls to |expand| and \.{\\numexpr}}
@!expand_depth_count:integer;
@!quoted_filename:boolean; {current file name is quoted}
@!stop_at_space:boolean; {whether |more_name| returns false for space}
@!resuming:boolean; {|main_control| continues from a saved state}
@!pages_at_safe_point:integer; {|total_pages| when |at_safe_point| last ran}

@ @<Set init...@>=interaction:=error_stop_mode;
expand_depth:=10000; expand_depth_count:=0;
stop_at_space:=true;
resuming:=false; pages_at_safe_point:=0;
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
if font_max>font_base+256 then bad:=16;
@y
if font_max>font_base+9000 then bad:=16;
@z
@x
link(p):=null; {provide an oft-desired initialization of the new node}
@y
link(p):=null; {provide an oft-desired initialization of the new node}
sync_tag(p);
@z
@x
  else  begin avail:=link(#); link(#):=null;
@y
  else  begin avail:=link(#); link(#):=null; sync_tag(#);
@z
@x
found: link(r):=null; {this node is now nonempty}
@y
found: link(r):=null; {this node is now nonempty}
sync_tag(r);
@z
@x
while words>0 do
  begin decr(words); mem[r+words]:=mem[p+words];
  end
@y
while words>0 do
  begin decr(words); mem[r+words]:=mem[p+words];
  end;
sync_copy(r,p)
@z

The primitive table and up to 9000 font identifiers get their own eqtb
regions, laid out as in TeX Live.
@x
@d frozen_null_font=frozen_control_sequence+10
  {permanent `\.{\\nullfont}'}
@y
@d frozen_null_font=frozen_control_sequence+12+prim_size
  {permanent `\.{\\nullfont}'}
@z
@x
@d undefined_control_sequence=frozen_null_font+257 {dummy location}
@y
@d undefined_control_sequence=frozen_null_font+9000+1 {dummy location}
@z
@x
begin sys_time:=12*60;
sys_day:=4; sys_month:=7; sys_year:=1776;  {self-evident truths}
@y
begin set_date_and_time;
@z

File names behave as in TeX Live: quoted and braced names may contain spaces,
`/' separates directories, and the last `.' starts the extension.
@x
begin area_delimiter:=0; ext_delimiter:=0;
end;
@y
begin area_delimiter:=0; ext_delimiter:=0; quoted_filename:=false;
end;
@z
@x
begin if c=" " then more_name:=false
else  begin str_room(1); append_char(c); {contribute |c| to the current string}
  if (c=">")or(c=":") then
    begin area_delimiter:=cur_length; ext_delimiter:=0;
    end
  else if (c=".")and(ext_delimiter=0) then ext_delimiter:=cur_length;
  more_name:=true;
  end;
end;
@y
begin if (c=" ") and stop_at_space and (not quoted_filename) then
  more_name:=false
else if c="""" then
  begin quoted_filename:=not quoted_filename; more_name:=true;
  end
else  begin str_room(1); append_char(c); {contribute |c| to the current string}
  if c="/" then
    begin area_delimiter:=cur_length; ext_delimiter:=0;
    end
  else if c="." then ext_delimiter:=cur_length;
  more_name:=true;
  end;
end;
@z

File names are printed as in TeX Live: zero means absent and names with spaces are quoted.
@x
procedure print_file_name(@!n,@!a,@!e:integer);
begin slow_print(a); slow_print(n); slow_print(e);
end;
@y
procedure print_file_name(@!n,@!a,@!e:integer);
var must_quote: boolean; {whether to quote the filename}
@!j:pool_pointer; {index into |str_pool|}
begin
must_quote:=false;
if a<>0 then begin j:=str_start[a];
  while (not must_quote) and (j<str_start[a+1]) do begin
    must_quote:=str_pool[j]=" "; incr(j); end; end;
if n<>0 then begin j:=str_start[n];
  while (not must_quote) and (j<str_start[n+1]) do begin
    must_quote:=str_pool[j]=" "; incr(j); end; end;
if e<>0 then begin j:=str_start[e];
  while (not must_quote) and (j<str_start[e+1]) do begin
    must_quote:=str_pool[j]=" "; incr(j); end; end;
if must_quote then print_char("""");
if a<>0 then for j:=str_start[a] to str_start[a+1]-1 do
  if so(str_pool[j])<>"""" then print(so(str_pool[j]));
if n<>0 then for j:=str_start[n] to str_start[n+1]-1 do
  if so(str_pool[j])<>"""" then print(so(str_pool[j]));
if e<>0 then for j:=str_start[e] to str_start[e+1]-1 do
  if so(str_pool[j])<>"""" then print(so(str_pool[j]));
if must_quote then print_char("""");
end;
@z
@x
@p procedure scan_file_name;
label done;
begin name_in_progress:=true; begin_name;
@<Get the next non-blank non-call...@>;
loop@+begin if (cur_cmd>other_char)or(cur_chr>255) then {not a character}
    begin back_input; goto done;
    end;
  if not more_name(cur_chr) then goto done;
  get_x_token;
  end;
done: end_name; name_in_progress:=false;
end;
@y
@p procedure scan_file_name_braced;
var @!save_scanner_status: small_number;
@!save_def_ref: pointer;
@!save_cur_cs: pointer;
@!s: str_number;
@!i: integer;
@!save_stop_at_space: boolean;
@!dummy: boolean;
begin save_scanner_status:=scanner_status;
save_def_ref:=def_ref; save_cur_cs:=cur_cs;
cur_cs:=warning_index;
if scan_toks(false,true)<>0 then do_nothing;
old_setting:=selector; selector:=new_string;
show_token_list(link(def_ref),null,pool_size-pool_ptr);
selector:=old_setting;
s:=make_string;
delete_token_ref(def_ref);
def_ref:=save_def_ref; cur_cs:=save_cur_cs;
scanner_status:=save_scanner_status;
save_stop_at_space:=stop_at_space; stop_at_space:=false;
begin_name;
for i:=str_start[s] to str_start[s+1]-1 do
  dummy:=more_name(str_pool[i]);
stop_at_space:=save_stop_at_space;
end;

procedure scan_file_name;
label done;
var @!save_warning_index: pointer;
begin name_in_progress:=true;
save_warning_index:=warning_index; warning_index:=cur_cs;
@<Get the next non-blank non-call...@>;
back_input;
if cur_cmd=left_brace then scan_file_name_braced
else  begin begin_name;
  @<Get the next non-blank non-call...@>;
  loop@+begin if (cur_cmd>other_char)or(cur_chr>255) then {not a character}
      begin back_input; goto done;
      end;
    if (cur_chr=" ")and(state<>token_list)and(loc>limit) then goto done;
    if not more_name(cur_chr) then goto done;
    get_x_token;
    end;
  end;
done: end_name; name_in_progress:=false;
warning_index:=save_warning_index;
end;
@z
@x
done: name:=a_make_name_string(cur_file);
@y
done: sync_file_opened; name:=a_make_name_string(cur_file);
@z

@x
@d char_info(#)==font_info[char_base[#]+char_info_end
@y
@d char_info(#)==font_info[char_base[#]+char_info_end
@d orig_char_info_end(#)==#].qqqq
@d orig_char_info(#)==font_info[char_base[#]+orig_char_info_end
@z
@x
  if is_valid_char(c) then
      output_one_char(c)
  else
      char_warning(f, c);
@y
  if is_valid_char(c) then
      begin sync_glyph(p,cur_h,cur_v,char_width(f)(char_info(f)(c)),f);
      output_one_char(c);
      end
  else
      char_warning(f, c);
@z
@x
@<Initialize variables as |pdf_ship_out| begins@>;
if type(p)=vlist_node then pdf_vlist_out@+else pdf_hlist_out;
@y
@<Initialize variables as |pdf_ship_out| begins@>;
sync_begin_ship(shipping_page);
if type(p)=vlist_node then pdf_vlist_out@+else pdf_hlist_out;
sync_end_ship(shipping_page);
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
@x
begin mem[lig_trick]:=mem[lig_char(p)]; link(lig_trick):=link(p);
@y
begin mem[lig_trick]:=mem[lig_char(p)]; link(lig_trick):=link(p);
sync_copy(lig_trick,p);
@z

The top of the main loop, right after a page is shipped out, is where the
host may save the whole state and later continue from it. Before the first
page, the host may also save it once the main file has gone past the
preamble, so edits on the first page need not run the preamble again.
@x
begin if every_job<>null then begin_token_list(every_job,every_job_text);
big_switch: get_x_token;@/
@y
begin if resuming then resuming:=false
else if every_job<>null then begin_token_list(every_job,every_job_text);
big_switch: if total_pages<>pages_at_safe_point then
  begin pages_at_safe_point:=total_pages; at_safe_point;
  end
else if (total_pages=0)and(in_open>0) then at_body_point;
get_x_token;@/
@z
