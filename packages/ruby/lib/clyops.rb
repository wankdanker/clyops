# frozen_string_literal: true

# clyops: declarative, one-line-per-option CLI parsing for Ruby. Behavior
# follows spec/SPEC.md in https://github.com/wankdanker/clyops.
#
#   require "clyops"
#
#   cli = Clyops::Cli.new
#   cli.arg "input", "Input file", "", "path"
#   cli.opt "PORT", "port", "p", "8080", "Server port", "Network", "port"
#   cli.opt "VERBOSE", "verbose", "v", "flag", "Verbose output"
#   args = cli.run
#   puts args.input, args.PORT, args.VERBOSE

require "json"
require "pathname"
require_relative "clyops/completions"

# Declarative CLI registration, parsing, validation, completion and logging.
# See Cli for program configuration and Values for resolved runtime keys.
module Clyops
  # Release version of this library.
  VERSION = "0.13.1"

  # -------------------------------------------------------------------------
  # Logging
  # -------------------------------------------------------------------------

  # @private
  COLORS = { "info" => "\e[1;37m", "warning" => "\e[0;33m", "error" => "\e[0;31m", "success" => "\e[0;32m" }.freeze
  @silent = ENV["CLYOPS_SILENT"] == "true"

  class << self
    # Suppress info/warn/error/success output (die and parse errors still print).
    attr_writer :silent

    # Write a timestamped log message; force bypasses the silent setting.
    # @param level [String] The level value.
    # @param msg [String] The msg value.
    # @param force [Boolean] The force value.
    # @return [Integer, nil] bytes written, or nil when suppressed.
    def emit(level, msg, force: false)
      return if @silent && !force

      tag = $stderr.tty? && !ENV["NO_COLOR"] ? "#{COLORS[level]}#{level}\e[0m" : level
      $stderr.write("#{Time.now.strftime('%Y-%m-%d %H:%M:%S')} [#{tag}] #{msg}\n")
    end

    # Write an informational message to stderr.
    # @param msg [String] The msg value.
    # @return [Integer, nil] bytes written, or nil when suppressed.
    def info(msg) = emit("info", msg)
    # Write a warning to stderr.
    # @param msg [String] The msg value.
    # @return [Integer, nil] bytes written, or nil when suppressed.
    def warn(msg) = emit("warning", msg)
    # Write an error to stderr.
    # @param msg [String] The msg value.
    # @return [Integer, nil] bytes written, or nil when suppressed.
    def error(msg) = emit("error", msg)
    # Write a success message to stderr.
    # @param msg [String] The msg value.
    # @return [Integer, nil] bytes written, or nil when suppressed.
    def success(msg) = emit("success", msg)

    # Print an error and exit with `code`. Never suppressed.
    # @param code [Integer] The code value.
    # @param msg [String] The msg value.
    # @return [void] the documented result.
    def die(code, msg)
      emit("error", msg, force: true)
      exit(code)
    end
  end

  # -------------------------------------------------------------------------
  # Rules
  # -------------------------------------------------------------------------

  # @private
  FIXED_RULES = {
    "int" => "integer", "float" => "number", "string" => "text", "path" => "path", "ip" => "IP address",
    "hostname" => "hostname", "url" => "URL", "port" => "port: 1-65535", "email" => "email address", "uuid" => "UUID",
    "json" => "JSON", "bool" => "true/false, yes/no, 1/0, on/off", "date:YYYY-MM-DD" => "date: YYYY-MM-DD",
    "file:exists" => "existing file", "file:readable" => "readable file", "file:writable" => "writable file",
    "file:executable" => "executable", "dir:exists" => "existing directory", "dir:writable" => "writable directory"
  }.freeze
  # @private
  EFFECTS = %w[read-only idempotent destructive network].freeze
  # Role names (spec section 1.3).
  ROLE_NAME = /\A[A-Za-z][A-Za-z0-9_.-]*\z/
  # @private
  HOSTNAME = /\A[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?(\.[a-zA-Z0-9]([a-zA-Z0-9-]{0,61}[a-zA-Z0-9])?)*\z/

  # A ValueError-like error carrying the spec's message for a value that fails its rule.
  class ValidationError < StandardError; end

  # Raised for a programming error in the registration (unknown rule, duplicate option).
  class DefinitionError < StandardError; end

  module_function

  # Convert a supported boolean word, or return nil when unknown.
  # @param value [Object] The value value.
  # @return [Boolean, nil] the documented result.
  def bool_word(value)
    case value.downcase
    when "true", "yes", "1", "on" then true
    when "false", "no", "0", "off" then false
    end
  end

  # Whether the validation rule is supported.
  # @param rule [String] Validation rule.
  # @return [Boolean] the documented result.
  def known_rule?(rule)
    return true if rule.empty? || FIXED_RULES.key?(rule)
    return true if rule.match?(/\Aint:(\d+-\d*|-\d+)\z/) || rule.match?(/\Afloat:(\d*\.?\d+-(\d*\.?\d+)?|-\d*\.?\d+)\z/)
    return true if rule.match?(/\Astring:(\d+|\d+-\d*|-\d+)\z/) || rule.match?(/\Achoice:.+\z/m)

    if rule.start_with?("regex:") && rule.length > 6
      begin
        Regexp.new(rule[6..])
        return true
      rescue RegexpError
        return false
      end
    end
    return !rule.start_with?("json:{") || json?(rule[5..]) if rule.start_with?("json:") && rule.length > 5

    false
  end

  # Split a parameterized range rule into lower and upper text bounds.
  # @param rule [String] Validation rule.
  # @return [Array<String>] the documented result.
  def bounds(rule)
    lo, _, hi = rule.split(":", 2)[1].partition("-")
    [lo, hi]
  end

  # Whether the rule denotes a path, file, or directory.
  # @param rule [String] Validation rule.
  # @return [Boolean] the documented result.
  def path_rule?(rule)
    rule == "path" || rule.start_with?("file:", "dir:")
  end

  # Help text for a validation rule (spec section 5).
  # @param rule [String] Validation rule.
  # @return [String] the documented result.
  def describe_rule(rule)
    return FIXED_RULES[rule] if FIXED_RULES.key?(rule)

    [["int:", "integer", ""], ["float:", "number", ""], ["string:", "text", " chars"]].each do |prefix, noun, suffix|
      next unless rule.start_with?(prefix)
      return "#{noun}: #{rule[prefix.length..]}#{suffix}" unless rule.include?("-")

      lo, hi = bounds(rule)
      return "#{noun}: #{lo}-#{hi}#{suffix}" if !lo.empty? && !hi.empty?
      return lo.empty? ? "#{noun}: <=#{hi}#{suffix}" : "#{noun}: >=#{lo}#{suffix}"
    end
    return "choices: #{rule[7..].split(',', -1).join(', ')}" if rule.start_with?("choice:")
    return "pattern: #{rule[6..]}" if rule.start_with?("regex:")
    return rule.start_with?("json:{") ? "JSON" : "JSON: #{rule[5..]}" if rule.start_with?("json:")

    rule
  end

  # Validate `value` against `rule` and return its typed form; raises
  # ValidationError with the spec's error text.
  # @param value [Object] The value value.
  # @param rule [String] Validation rule.
  # @param name [String] Name identifying the value, command, or program.
  # @return [String, Integer, Float, Boolean] the documented result.
  def validate(value, rule, name)
    fail_with = ->(msg) { raise ValidationError, "#{name} #{msg}" }
    check_bounds = lambda do |num|
      lo, hi = bounds(rule)
      fail_with.("must be >= #{lo}, got #{value}") if !lo.empty? && num < lo.to_f
      fail_with.("must be <= #{hi}, got #{value}") if !hi.empty? && num > hi.to_f
    end

    if rule == "int" || rule.start_with?("int:")
      fail_with.("must be an integer, got '#{value}'") unless value.match?(/\A-?[0-9]+\z/)
      num = Integer(value, 10)
      check_bounds.(num) unless rule == "int"
      return num
    end
    if rule == "float" || rule.start_with?("float:")
      fail_with.("must be a number, got '#{value}'") unless value.match?(/\A-?[0-9]*\.?[0-9]+\z/)
      num = Float(value.sub(/\A(-?)\./, '\10.'))
      check_bounds.(num) unless rule == "float"
      return num
    end
    if rule.start_with?("string:")
      length = value.length
      if rule.include?("-")
        lo, hi = bounds(rule)
        fail_with.("must be at least #{lo} characters, got #{length}") if !lo.empty? && length < lo.to_i
        fail_with.("must be at most #{hi} characters, got #{length}") if !hi.empty? && length > hi.to_i
      elsif length != rule[7..].to_i
        fail_with.("must be exactly #{rule[7..]} characters, got #{length}")
      end
      return value
    end
    if rule.start_with?("choice:")
      choices = rule[7..].split(",", -1)
      fail_with.("must be one of: #{choices.join(', ')}, got '#{value}'") unless choices.include?(value)
      return value
    end
    if rule.start_with?("regex:")
      fail_with.("does not match required pattern, got '#{value}'") unless value.match?(Regexp.new(rule[6..]))
      return value
    end
    rule = "json" if rule.start_with?("json:")

    case rule
    when "bool"
      b = bool_word(value)
      fail_with.("must be a boolean (true/false, yes/no, 1/0, on/off), got '#{value}'") if b.nil?
      return b
    when "port"
      unless value.match?(/\A[0-9]+\z/) && (1..65_535).cover?(value.to_i)
        fail_with.("must be a valid port (1-65535), got '#{value}'")
      end
      return value.to_i
    when "ip"
      unless value.match?(/\A([0-9]{1,3}\.){3}[0-9]{1,3}\z/) || value.match?(/\A([0-9a-fA-F]{0,4}:){1,7}[0-9a-fA-F]{0,4}\z/)
        fail_with.("must be a valid IP address, got '#{value}'")
      end
    when "hostname"
      fail_with.("must be a valid hostname, got '#{value}'") unless value.match?(HOSTNAME)
    when "url"
      fail_with.("must be a valid URL, got '#{value}'") unless value.match?(%r{\Ahttps?://[a-zA-Z0-9.-]+(:[0-9]+)?(/.*)?\z}m)
    when "email"
      fail_with.("must be a valid email address, got '#{value}'") unless value.match?(/\A[a-zA-Z0-9._%+-]+@[a-zA-Z0-9.-]+\.[a-zA-Z]{2,}\z/)
    when "uuid"
      unless value.match?(/\A[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}\z/)
        fail_with.("must be a valid UUID, got '#{value}'")
      end
    when "json"
      fail_with.("must be valid JSON, got '#{value}'") unless json?(value)
    when "date:YYYY-MM-DD"
      fail_with.("must be in YYYY-MM-DD format, got '#{value}'") unless value.match?(/\A[0-9]{4}-[0-9]{2}-[0-9]{2}\z/)
    when "file:exists"
      fail_with.("file does not exist: #{value}") unless File.file?(value)
    when "file:readable"
      fail_with.("file is not readable: #{value}") unless File.readable?(value)
    when "file:writable"
      if File.exist?(value) || File.symlink?(value)
        fail_with.("file is not writable: #{value}") unless File.writable?(value)
      else
        dir = dirname(value)
        fail_with.("directory is not writable: #{dir}") unless File.directory?(dir) && File.writable?(dir)
      end
    when "file:executable"
      fail_with.("is not an executable: #{value}") unless executable?(value)
    when "dir:exists"
      fail_with.("directory does not exist: #{value}") unless File.directory?(value)
    when "dir:writable"
      fail_with.("directory does not exist or is not writable: #{value}") unless File.directory?(value) && File.writable?(value)
    end
    value
  end

  # Whether `text` is exactly one JSON value, by the grammar in spec section 5.
  # @param text [String] The value.
  # @return [Boolean] true when it is valid JSON.
  def json?(text)
    JsonGrammar.new(text).valid?
  end

  # The JSON Schema a `json:SCHEMA` rule names (spec section 5), or nil: inline
  # JSON, `{"$ref" => URL}`, or a file read relative to `root`. A file that
  # can't be read or isn't JSON is a warning and nil.
  # @param rule [String] The validation rule.
  # @param root [String] The base directory for a relative path.
  # @param name [String] The option or argument name, for the warning.
  # @return [Object, nil] the schema.
  def rule_schema(rule, root, name)
    return nil unless rule.start_with?("json:")

    spec = rule[5..]
    return JSON.parse(spec) if spec.start_with?("{")
    return { "$ref" => spec } if spec.match?(/\A[A-Za-z][A-Za-z0-9+.-]+:/)

    path = normpath(root, spec)
    begin
      text = File.read(path, encoding: "UTF-8")
      return JSON.parse(text) if text.valid_encoding? && json?(text)
    rescue SystemCallError, IOError
      nil
    end
    Clyops.emit("warning", "#{name} schema is not a readable JSON file: #{path}", force: true)
    nil
  end

  # @private
  # A JSON grammar check over the bytes of a string (spec section 5).
  class JsonGrammar
    MAX_DEPTH = 512
    SPACE = " \t\n\r".bytes.freeze
    ESCAPES = '"\\/bfnrt'.bytes.freeze
    HEX = "0123456789abcdefABCDEF".bytes.freeze
    WORDS = %w[true false null].freeze

    def initialize(text)
      @text = text.b
      @i = 0
    end

    def valid?
      return false unless value(0)

      skip_space
      @i == @text.bytesize
    end

    private

    def at(k = @i)
      @text.getbyte(k)
    end

    def skip_space
      @i += 1 while SPACE.include?(at)
    end

    def digits
      start = @i
      @i += 1 while (c = at) && c.between?(48, 57)
      @i > start
    end

    def string
      @i += 1
      while (c = at)
        if c == 34
          @i += 1
          return true
        end
        return false if c < 0x20

        if c == 92
          e = at(@i + 1)
          if e && ESCAPES.include?(e)
            @i += 2
          elsif e == 117 && (2..5).all? { |k| HEX.include?(at(@i + k)) }
            @i += 6
          else
            return false
          end
        else
          @i += 1
        end
      end
      false
    end

    def number
      @i += 1 if at == 45
      if at == 48
        @i += 1
      else
        return false unless (c = at) && c.between?(49, 57) && digits
      end
      if at == 46
        @i += 1
        return false unless digits
      end
      if [101, 69].include?(at)
        @i += 1
        @i += 1 if [43, 45].include?(at)
        return false unless digits
      end
      true
    end

    def value(depth)
      skip_space
      c = at
      if [123, 91].include?(c)
        return false if depth >= MAX_DEPTH

        close = c == 123 ? 125 : 93
        @i += 1
        skip_space
        if at == close
          @i += 1
          return true
        end
        loop do
          if c == 123
            skip_space
            return false unless at == 34 && string

            skip_space
            return false unless at == 58

            @i += 1
          end
          return false unless value(depth + 1)

          skip_space
          case at
          when 44 then @i += 1
          when close
            @i += 1
            return true
          else return false
          end
        end
      end
      return string if c == 34
      return number if c == 45 || (c && c.between?(48, 57))

      word = WORDS.find { |w| @text.byteslice(@i, w.bytesize) == w }
      return false unless word

      @i += word.bytesize
      true
    end
  end

  # Whether a `file:executable` value names a program on PATH rather than a
  # path (spec section 5).
  # @param value [String] The value.
  # @return [Boolean] true for a bare name.
  def bare_program?(value)
    !value.empty? && !value.include?("/") && !(File::ALT_SEPARATOR && value.include?(File::ALT_SEPARATOR))
  end

  # Whether `value` is a program: a bare name found on PATH, or a path to an
  # executable regular file (spec section 5).
  # @param value [String] The value.
  # @param env [Hash] The environment holding PATH (and PATHEXT on Windows).
  # @return [Boolean] true when it can be run.
  def executable?(value, env = ENV)
    return executable_file?(value) unless bare_program?(value)

    exts = File::ALT_SEPARATOR ? [""] + env.fetch("PATHEXT", ".COM;.EXE;.BAT;.CMD").split(";").reject(&:empty?) : [""]
    env.fetch("PATH", "").split(File::PATH_SEPARATOR).reject(&:empty?).any? do |dir|
      exts.any? { |ext| executable_file?(File.join(dir, value + ext)) }
    end
  end

  # A regular file the user may run; Windows has no execute bit, so one that exists.
  # @param path [String] The path.
  # @return [Boolean] true when it is one.
  def executable_file?(path)
    File.file?(path) && (!File::ALT_SEPARATOR.nil? || File.executable?(path))
  end

  # Whether paths follow the Windows rules of spec section 6 on this platform.
  WINDOWS = !File::ALT_SEPARATOR.nil?

  # Split `path` into its absolute prefix and the rest, or nil when it is
  # relative. POSIX: `/`. Windows (`win`): a drive root (`C:\`, `C:/`), a UNC
  # share (`\\server\share\`), or a single leading separator; the prefix uses `\`.
  # @param path [String] The path.
  # @param win [Boolean] Whether to apply the Windows rules.
  # @return [Array(String, String), nil] the prefix and the rest.
  def split_root(path, win)
    return path.start_with?("/") ? ["/", path[1..]] : nil unless win
    return ["#{path[0]}:\\", path[3..]] if path.match?(%r{\A[A-Za-z]:[\\/]})

    if (unc = path.match(%r{\A[\\/]{2}([^\\/]+)[\\/]([^\\/]+)(?:[\\/](.*))?\z}m))
      return ["\\\\#{unc[1]}\\#{unc[2]}\\", unc[3] || ""]
    end
    path.match?(%r{\A[\\/]}) ? ["\\", path[1..]] : nil
  end

  # The directory part of `path`, in the Windows style when `win`.
  # @param path [String] The path.
  # @param win [Boolean] Whether to apply the Windows rules.
  # @return [String] the directory (`.` when there is none).
  def dirname_in(path, win)
    return File.dirname(path) unless win

    prefix, rest = split_root(path, true) || ["", path]
    i = rest.rindex(%r{[\\/]})
    return prefix + rest[0...i] if i

    prefix.empty? ? "." : prefix
  end

  # `value` joined onto `base` unless absolute, normalized lexically (no
  # symlinks), in the Windows style when `win`.
  # @param base [String] The base directory.
  # @param value [String] The path.
  # @param win [Boolean] Whether to apply the Windows rules.
  # @return [String] the joined path.
  def join_norm_in(base, value, win)
    return Pathname.new(base).join(value).cleanpath.to_s unless win

    joined = split_root(value, true) ? value : "#{base}/#{value}"
    prefix, rest = split_root(joined, true) || ["", joined]
    parts = []
    rest.split(%r{[\\/]}).each do |part|
      next if part.empty? || part == "."

      part == ".." ? parts.pop : parts.push(part)
    end
    prefix + parts.join("\\")
  end

  # Join and normalize like Python's os.path.normpath(os.path.join(...)): an
  # absolute `value` replaces `base`. Windows paths follow spec section 6.
  # @param base [String] The base value.
  # @param value [Object] The value value.
  # @return [String] the documented result.
  def normpath(base, value)
    join_norm_in(base, value, WINDOWS)
  end

  # The directory part of `path` on this platform.
  # @param path [String] The path.
  # @return [String] the directory.
  def dirname(path)
    dirname_in(path, WINDOWS)
  end

  # Resolve a path value against `base` (spec section 6).
  # @param value [Object] The value value.
  # @param base [String] The base value.
  # @param search_dirs [Array<String>] The search dirs value.
  # @return [String] the documented result.
  def resolve_path(value, base, search_dirs = [])
    resolve_path_in(value, base, search_dirs, WINDOWS)
  end

  # {resolve_path} in the Windows style when `win`.
  # @param value [String] The value.
  # @param base [String] The base directory.
  # @param search_dirs [Array<String>] Fallback directories for bare names.
  # @param win [Boolean] Whether to apply the Windows rules.
  # @return [String] the resolved path.
  def resolve_path_in(value, base, search_dirs, win)
    return value if value.empty? || %w[- disabled optional].include?(value)
    return value if split_root(value, win) || value.match?(/\A[A-Za-z][A-Za-z0-9+.-]+:/)

    from_base = join_norm_in(base, value, win)
    plain = win ? value.tr("\\", "/") : value
    if !plain.match?(%r{\A\.\.?(/|\z)}) && !search_dirs.empty? && !File.exist?(from_base)
      search_dirs.each do |dir|
        candidate = join_norm_in(dir, value, win)
        return candidate if File.exist?(candidate)
      end
    end
    from_base
  end

  # Greedy word wrap that keeps existing line breaks (spec section 7).
  # @param text [String] The text value.
  # @param width [Integer] The width value.
  # @return [Array<String>] the documented result.
  def wrap_text(text, width)
    text.split(/\r?\n/, -1).flat_map do |original|
      words = original.split
      next [""] if words.empty?

      out = []
      line = +""
      words.each do |word|
        if line.empty?
          line = +word
        elsif line.length + 1 + word.length <= width
          line << " " << word
        else
          out << line
          line = +word
        end
      end
      out << line
    end
  end

  # JSON with two-space indents and empty arrays and objects written as
  # [] and {}, whatever the json gem version. A raw newline only appears
  # between JSON tokens (in strings it is escaped), so this can't touch values.
  # @param value [Object] The value value.
  # @return [String] the documented result.
  def pretty_json(value)
    JSON.pretty_generate(value).gsub(/\[\n\s*\]/, "[]").gsub(/\{\n\s*\}/, "{}")
  end

  # Return completion kind and values for the validation rule.
  # @param rule [String] Validation rule.
  # @param search_dirs [Array<String>] The search dirs value.
  # @return [Array<String>] the documented result.
  def completion_kind(rule, search_dirs)
    return ["command", search_dirs.join(":")] if rule == "file:executable"
    return ["file", search_dirs.join(":")] if rule == "path" || rule.start_with?("file:")
    return ["dir", search_dirs.join(":")] if rule.start_with?("dir:")
    return ["choice", rule[7..]] if rule.start_with?("choice:")
    return ["choice", "true,false"] if rule == "bool"
    return ["host", ""] if %w[hostname ip].include?(rule)

    rule.empty? ? ["default", ""] : ["none", ""]
  end

  # What a completer is asked for (spec section 9.2): the words typed after the
  # program's command words, the text being completed (empty for shell
  # completion), the most values wanted (0 means no limit) and how many
  # matching values to skip.
  CompleteRequest = Struct.new(:words, :prefix, :limit, :offset, keyword_init: true)

  # A page of values (spec section 9.3): the values, at most the limit asked
  # for, and whether values beyond the limit were left out.
  ValuesPage = Struct.new(:values, :more, keyword_init: true) do
    # The page as compact JSON, as --complete-values prints it.
    # @return [String] {"values":[...],"more":false}
    def to_json(*args) = { "values" => values, "more" => more }.to_json(*args)
  end

  # @private
  CompleterDef = Struct.new(:fn, :paged)

  # @private
  SHELL_COMPLETION_LIMIT = 1000

  # Ask a completer for a page of values (spec section 9.2): the library pages
  # unless the completer was registered as paged. `shell` also drops values the
  # completion scripts would split. Raises when the completer fails.
  # @param completer [CompleterDef] The registered completer and its mode.
  # @param words [Array<String>] Words typed after the program's commands.
  # @param prefix [String] The text being completed.
  # @param limit [Integer] The most values wanted.
  # @param offset [Integer] How many matching values to skip.
  # @param shell [Boolean] Whether the values are for a completion record.
  # @return [Clyops::ValuesPage] the page.
  def list_values(completer, words, prefix, limit, offset, shell)
    request = if completer.paged
                CompleteRequest.new(words: words.dup, prefix: prefix, limit: limit + 1, offset: offset)
              else
                CompleteRequest.new(words: words.dup, prefix: prefix, limit: 0, offset: 0)
              end
    list = completer.fn.call(request)
    raise TypeError, "a completer returns a list of strings" unless list.is_a?(Array)

    values = list.select { |v| v.is_a?(String) && !v.empty? && !(shell && v.match?(/[, \t\r\n]/)) }.uniq
    values = values.select { |v| v.start_with?(prefix) }.drop(offset) unless completer.paged
    ValuesPage.new(values: values.take(limit), more: values.length > limit)
  end

  # Return the kind and values of a completion record, asking the completer first (spec section 9.2).
  # @param rule [String] Validation rule.
  # @param search_dirs [Array<String>] The search dirs value.
  # @param completer [CompleterDef, nil] The registered completer, if any.
  # @param words [Array<String>] Words typed after the program's commands.
  # @return [Array<String>] the documented result.
  def completion_record(rule, search_dirs, completer, words)
    if completer
      begin
        return ["choice", list_values(completer, words, "", SHELL_COMPLETION_LIMIT, 0, true).values.join(",")]
      rescue StandardError, ScriptError
        # keep the rule's completion
      end
    end
    completion_kind(rule, search_dirs)
  end

  # -------------------------------------------------------------------------
  # Cli
  # -------------------------------------------------------------------------

  # @private
  Option = Struct.new(:var, :long, :short, :kind, :default, :required, :description, :group, :rule, :search_dirs,
                      :secret, :completer) do
    def label
      head = short.empty? ? "    --#{long}" : "-#{short}, --#{long}"
      kind == "flag" ? head : "#{head}=<value>"
    end

    def bool_like?
      kind == "flag" || %w[bool choice:true,false choice:false,true].include?(rule)
    end
  end

  # @private
  Arg = Struct.new(:name, :description, :default, :rule, :variadic, :completer)

  # status is "ok", "help" or "error".
  ParseResult = Struct.new(:status, :error, :show_usage, :detail) do
    # Create a non-exiting parse outcome.
    # @param status [String] ok, help, or error.
    # @param error [String] failure message.
    # @param show_usage [Boolean] whether help should accompany the error.
    # @param detail [Array<String>] extra failure details.
    def initialize(status, error = "", show_usage = true, detail = []) = super
  end

  # Resolved values: keys are option vars and argument names, also readable as methods (args.PORT).
  class Values < Hash
    # Read a resolved key as a method; unknown names raise NoMethodError.
    # @return [String, Integer, Float, Boolean, Array, nil]
    def method_missing(name, *args)
      key = name.to_s
      return self[key] if args.empty? && key?(key)

      super
    end

    # Whether the requested name is a resolved key or an inherited method.
    # @return [Boolean]
    def respond_to_missing?(name, include_private = false) = key?(name.to_s) || super
  end

  # @private
  class ParseError < StandardError; end
  private_constant :ParseError

  # A program's command-line interface. Register options and arguments, then call run (or parse).
  class Cli
    # Program name shown in help and completion.
    # @return [String]
    attr_accessor :name
    # Resolved runtime values.
    # @return [Clyops::Values]
    attr_reader :values
    # Working directory for CLI paths.
    # @return [String]
    attr_reader :cwd
    # Base directory for default and environment paths.
    # @return [String]
    attr_reader :root
    # Environment used during parsing.
    # @return [Hash{String => String}]
    attr_reader :env

    # Create a CLI from the supplied name, root, working directory and environment; nil uses process defaults.
    # @param name [String] Name identifying the value, command, or program.
    # @param root [String, nil] The root value.
    # @param cwd [String, nil] The cwd value.
    # @param env [Hash{String => String}, nil] The env value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def initialize(name: nil, root: nil, cwd: nil, env: nil)
      @name = name || File.basename($PROGRAM_NAME || "cli")
      @cwd = cwd || Dir.pwd
      @root = Clyops.normpath(@cwd, root.to_s.empty? ? "." : root)
      @env = env || ENV.to_h
      @description = ""
      @epilog = ""
      @values = Values.new
      @options = []
      @by_long = {}
      @by_short = {}
      @args = []
      @commands = []
      @config_option = ""
      @config_prefixes = []
      @raw = {}
      @arg_raw = {}
      @sources = {}
      @config = {} # key -> [value, dir]
      @effects = []
      @stdin = nil
      @stdout = nil
      @roles = []
      @fd_map_cache = nil # CLYOPS_FDS as read once (spec section 14)
      @constraints = []
      @children = []
      @parent = nil
      @word = ""
      # The command selected by the last parse (this one when it has no commands).
      @selected = self
    end

    # -- registration -------------------------------------------------------

    # Set the help description and return this CLI.
    # @param text [String] The text value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def set_description(text) = tap { @description = text }
    # Set the final help text and return this CLI.
    # @param text [String] The text value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def set_epilog(text) = tap { @epilog = text }

    # What running the program does: read-only, idempotent, destructive, network.
    # @param effects [Array<String>] The effects value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def set_effects(*effects)
      effects.each { |e| raise DefinitionError, "Unknown effect '#{e}'" unless EFFECTS.include?(e) }
      @effects = effects
      self
    end

    # What the program reads on stdin; `content_type` is a MIME type or a comma-separated list.
    # @param description [String] The description value.
    # @param content_type [String] The content type value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def set_stdin(description, content_type = "") = tap { @stdin = { "description" => description, "contentType" => content_type } }
    # What the program writes on stdout; undeclared means text.
    # @param description [String] The description value.
    # @param content_type [String] The content type value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def set_stdout(description, content_type = "") = tap { @stdout = { "description" => description, "contentType" => content_type } }

    # Declare a role (spec section 1.3): a stream the program writes ("out") or reads ("in") on a
    # descriptor its runner chooses.
    # @param name [String] meta, progress, log, result or another agreed name.
    # @param direction [String] "out" or "in".
    # @param description [String] The description value.
    # @param content_type [String] The MIME type.
    # @param schema [Hash, String, nil] A JSON Schema (Hash or JSON text) for each document or line.
    # @return [Clyops::Cli] this CLI or the new child command.
    def role(name, direction, description, content_type = "", schema = nil)
      raise DefinitionError, "Invalid role name '#{name}'" unless name.match?(ROLE_NAME)
      raise DefinitionError, "Unknown role direction '#{direction}'" unless %w[in out].include?(direction)
      raise DefinitionError, "Duplicate role '#{name}'" if @roles.any? { |r| r["name"] == name }

      schema = JSON.parse(schema) if schema.is_a?(String)
      @roles << { "name" => name, "direction" => direction, "description" => description,
                  "contentType" => content_type, "schema" => schema }
      self
    end

    # The descriptor for a declared role when CLYOPS_FDS maps it and it is open, else nil (spec section 14).
    # @param name [String] The role name.
    # @return [Integer, nil] the descriptor, or nil.
    def fd_open(name)
      find_role(name) ? mapped_fd(name) : nil
    end

    # Write a line to a declared "out" role (spec section 14): a String as is, anything else as compact
    # JSON, then a newline. Does nothing when the runner didn't map it; write errors are ignored.
    # @param name [String] The role name.
    # @param value [Object] The text or JSON value to write.
    # @return [void]
    def emit(name, value)
      decl = find_role(name)
      raise DefinitionError, "Unknown role '#{name}'" unless decl
      raise DefinitionError, "Role '#{name}' is not an output" unless decl["direction"] == "out"

      fd = mapped_fd(name)
      return unless fd

      text = value.is_a?(String) ? value.dup : JSON.generate(value)
      text << "\n" unless text.end_with?("\n")
      begin
        # autoclose: false leaves the runner's descriptor open when the IO is collected.
        IO.for_fd(fd, "w", autoclose: false).syswrite(text)
      rescue SystemCallError, IOError
        nil # The reader went away; a role is optional, so the program carries on.
      end
      nil
    end

    # The CLYOPS_FDS value passing these roles on to a program this one starts (spec section 14).
    # @param names [Array<String>] The role names.
    # @return [String] e.g. "progress:4", or "" when none are mapped.
    def forward_fds(*names)
      names.filter_map { |n| (fd = mapped_fd(n)) && "#{n}:#{fd}" }.join(",")
    end

    # At most one of these options may be given.
    # @param longs [Array<String>] The longs value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def exclusive(*longs) = add_constraint("exclusive", longs)
    # When the first option is given, the others must be too.
    # @param long [String] Long option name without --.
    # @param longs [Array<String>] The longs value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def requires(long, *longs) = add_constraint("requires", [long, *longs])
    # At least one of these options must be given.
    # @param longs [Array<String>] The longs value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def one_of(*longs) = add_constraint("oneOf", longs)

    # Register a command (spec section 1.7) and return it, to register its options and arguments on.
    # @param name [String] Name identifying the value, command, or program.
    # @param description [String] The description value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def command(name, description = "")
      raise DefinitionError, "Cannot mix commands and positional arguments" unless @args.empty?
      raise DefinitionError, "Duplicate command #{name}" if @children.any? { |c| c.word == name }

      child = Cli.new(name: "#{@name} #{name}", root: @root, cwd: @cwd, env: @env)
      child.adopt(self, name, description)
      @children << child
      child
    end

    # The command words selected by the last parse, e.g. ["db", "migrate"].
    # @return [Array<String>] the documented result.
    def command_path
      words = []
      node = @selected
      while node && !node.equal?(self)
        words.unshift(node.word)
        node = node.parent
      end
      words
    end

    # `option` holds the config file path; `prefixes` is comma-separated.
    # @param option [String] The option value.
    # @param prefixes [String] The prefixes value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def set_config(option, prefixes)
      @config_option = option
      @config_prefixes = prefixes.split(",").map(&:strip).reject(&:empty?)
      self
    end

    # Require a command on PATH; description and install_hint explain a missing executable.
    # @param command [String] The command value.
    # @param description [String] The description value.
    # @param install_hint [String] The install hint value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def require_command(command, description, install_hint = "")
      @commands << [command, description, install_hint]
      self
    end

    # Fallback dirs (colon-separated, relative to root) for bare relative values of a path option.
    # @param long [String] Long option name without --.
    # @param dirs [String, Array<String>] The dirs value.
    # @return [Clyops::Cli] this CLI or the new child command.
    def set_path_search(long, dirs)
      opt = @by_long.fetch(long)
      items = dirs.is_a?(String) ? dirs.split(":") : dirs
      opt.search_dirs = items.reject(&:empty?).map { |d| Clyops.normpath(@root, d) }
      opt.rule = "path" if opt.rule.empty?
      self
    end

    # List the values of the value option or argument `name` of this level (spec section 9.2),
    # for shell completion and --complete-values. The completer gets a CompleteRequest (the words
    # typed after the commands, a prefix, a limit and an offset) and returns strings. The library
    # keeps the values starting with the prefix and pages them, unless `paged` is set: then the
    # completer applies the prefix, offset and limit itself, as a database query can. It doesn't
    # validate anything. Registering a name again replaces it.
    # @param name [String] Long option name without --, or positional argument name.
    # @param callable [#call, nil] The completer, when no block is given.
    # @param paged [Boolean] Whether the completer applies the prefix, offset and limit itself.
    # @yieldparam request [Clyops::CompleteRequest] What is asked for.
    # @yieldreturn [Array<String>] Values to offer.
    # @return [Clyops::Cli] this CLI or the new child command.
    def complete(name, callable = nil, paged: false, &block)
      fn = callable || block
      raise ArgumentError, "complete needs a callable or a block" unless fn.respond_to?(:call)

      target = @by_long[name] || @args.find { |a| a.name == name }
      raise DefinitionError, "Unknown option or argument '#{name}' for complete" unless target
      raise DefinitionError, "Flag --#{name} takes no value to complete" if target.is_a?(Option) && target.kind == "flag"

      target.completer = CompleterDef.new(fn, paged ? true : false)
      self
    end

    # A page of the values of `name` (spec section 9.3): an option of the chain selected by
    # `words` (nearest first) or an argument of that command. Raises ArgumentError with
    # `No completer for 'NAME'` or `Completer for 'NAME' failed`.
    # @param name [String] Long option name without --, or positional argument name.
    # @param prefix [String] The text being completed.
    # @param limit [Integer] The most values wanted (at least 1).
    # @param offset [Integer] How many matching values to skip.
    # @param words [Array<String>] Words typed after the program name.
    # @return [Clyops::ValuesPage] the values and whether more remain.
    def complete_values(name, prefix, limit, offset, words = [])
      words = words.to_a
      node, skip = follow_words(words)
      completer = nil
      if node
        n = node
        while n && completer.nil?
          completer = n.by_long[name]&.completer
          n = n.parent
        end
        completer ||= node.args.find { |a| a.name == name }&.completer
      end
      raise ArgumentError, "No completer for '#{name}'" unless completer

      begin
        Clyops.list_values(completer, words.drop(skip), prefix, limit, offset, false)
      rescue StandardError, ScriptError
        raise ArgumentError, "Completer for '#{name}' failed"
      end
    end

    # Register an option. `default` is a value, "flag", "optional", or "" (required).
    # @param var [String] Variable and environment key.
    # @param long [String] Long option name without --.
    # @param short [String] The short value.
    # @param default [String] Default text, flag, optional, or empty for required.
    # @param description [String] The description value.
    # @param group [String] The group value.
    # @param rule [String] Validation rule.
    # @return [Clyops::Cli] this CLI or the new child command.
    def opt(var, long, short = "", default = "", description = "", group = "Options", rule = "")
      kind = default == "flag" ? "flag" : "value"
      value = %w[flag optional].include?(default) ? "" : default
      add(Option.new(var, long, short, kind, value, default == "", description, group, rule, [], false))
    end

    # Register a repeatable option whose values accumulate into a list.
    # @param var [String] Variable and environment key.
    # @param long [String] Long option name without --.
    # @param short [String] The short value.
    # @param description [String] The description value.
    # @param group [String] The group value.
    # @param rule [String] Validation rule.
    # @return [Clyops::Cli] this CLI or the new child command.
    def opt_array(var, long, short = "", description = "", group = "Options", rule = "")
      add(Option.new(var, long, short, "array", "", false, description, group, rule, [], false))
    end

    # Register a positional argument. An empty default makes it required.
    # @param name [String] Name identifying the value, command, or program.
    # @param description [String] The description value.
    # @param default [String] Default text, flag, optional, or empty for required.
    # @param rule [String] Validation rule.
    # @return [Clyops::Cli] this CLI or the new child command.
    def arg(name, description = "", default = "", rule = "")
      add_arg(Arg.new(name, description, default, rule, false))
    end

    # Register a final positional argument that collects all remaining tokens.
    # @param name [String] Name identifying the value, command, or program.
    # @param description [String] The description value.
    # @param rule [String] Validation rule.
    # @return [Clyops::Cli] this CLI or the new child command.
    def arg_variadic(name, description = "", rule = "")
      add_arg(Arg.new(name, description, "", rule, true))
    end

    # -- parsing ------------------------------------------------------------

    # Parse without exiting. Values are in `values` when status is "ok".
    # @param argv [Array<String>] Arguments excluding the executable name.
    # @return [Clyops::ParseResult] the documented result.
    def parse(argv = ARGV)
      @raw = {}
      @arg_raw = {}
      @sources = {}
      @config = {}
      @values = Values.new
      @selected = self
      fd_mapping
      ensure_help

      scan_error = nil
      begin
        scan(argv.to_a)
        load_config unless @config_option.empty?
      rescue ParseError => e
        scan_error = e.message
      end
      return ParseResult.new("help") if @raw["help"] == "true"
      return ParseResult.new("error", scan_error) if scan_error

      begin
        resolve
      rescue ParseError, ValidationError => e
        return ParseResult.new("error", e.message)
      end

      missing_cmds = chain.reverse.flat_map { |n| n.commands }.reject { |c| which(c[0]) }
      unless missing_cmds.empty?
        detail = missing_cmds.flat_map do |cmd, desc, hint|
          ["  #{cmd} - #{desc}"] + (hint.empty? ? [] : ["    Install: #{hint}"])
        end
        return ParseResult.new("error", "Missing required command(s): #{missing_cmds.map(&:first).join(', ')}", false, detail)
      end

      missing = chain_options.select { |o| o.required && @raw[o.long].to_s.empty? }.map { |o| "--#{o.long}" }
      return ParseResult.new("error", "Missing required argument(s): #{missing.join(' ')}") unless missing.empty?

      conflict = check_constraints
      return ParseResult.new("error", conflict) if conflict

      warn_unopened_roles
      ParseResult.new("ok")
    end

    # Parse like a CLI: handles --help, --help-json-schema, --completion,
    # --bash-completion and --complete-values, prints errors and exits on failure.
    # Returns the values.
    # @param argv [Array<String>] Arguments excluding the executable name.
    # @return [Clyops::Values] the documented result.
    def run(argv = ARGV)
      argv = argv.to_a
      head = argv.include?("--") ? argv[0...argv.index("--")] : argv
      if head.include?("--help-json-schema")
        $stdout.write("#{json_schema}\n")
        exit(0)
      end
      if (at = head.index("--complete-values"))
        ensure_help
        name, prefix, limit, offset = argv[(at + 1)..(at + 4)]
        unless offset && limit.match?(/\A[0-9]+\z/) && offset.match?(/\A[0-9]+\z/) && limit.to_i >= 1 &&
               limit.to_i <= 1_000_000_000 && offset.to_i <= 1_000_000_000
          Clyops.die(1, "LIMIT and OFFSET must be integers (LIMIT >= 1)")
        end
        rest = argv.drop(at + 5)
        words = rest.include?("--") ? rest[(rest.index("--") + 1)..] : []
        page = begin
          complete_values(name, prefix, limit.to_i, offset.to_i, words)
        rescue ArgumentError => e
          Clyops.die(1, e.message)
        end
        utf8 = page.values.map { |v| v.dup.force_encoding(Encoding::UTF_8).scrub }
        $stdout.write("#{JSON.generate({ 'values' => utf8, 'more' => page.more })}\n")
        exit(0)
      end
      if head.include?("--bash-completion")
        $stdout.write(completion_data(argv.include?("--") ? argv[(argv.index("--") + 1)..] : []))
        exit(0)
      end
      if (i = head.index("--completion"))
        shell = head[i + 1].to_s
        script = completion_script(shell)
        Clyops.die(1, "Unknown shell '#{shell}' (expected bash, zsh or fish)") if script.nil?
        $stdout.write(script)
        exit(0)
      end

      result = parse(argv)
      if result.status == "help"
        $stdout.write(usage)
        exit(0)
      end
      if result.status == "error"
        Clyops.emit("error", result.error, force: true)
        result.detail.each { |line| $stderr.write("#{line}\n") }
        $stderr.write(usage) if result.show_usage
        exit(1)
      end
      @values
    end

    # -- accessors ----------------------------------------------------------

    # Return a resolved variable or argument value, or nil when absent.
    # @param name [String] Name identifying the value, command, or program.
    # @return [String, Integer, Float, Boolean, Array, nil] the documented result.
    def get(name) = @values[name]

    # Where an option's value came from: cli, config, env, default or unset.
    # @param long [String] Long option name without --.
    # @return [String] the documented result.
    def source(long) = @sources.fetch(long.delete_prefix("--"), "unset")
    # Whether the option came from the command line.
    # @param long [String] Long option name without --.
    # @return [Boolean] the documented result.
    def set?(long) = source(long) == "cli"
    # Whether the option came from CLI, config, or environment rather than a default.
    # @param long [String] Long option name without --.
    # @return [Boolean] the documented result.
    def explicitly_set?(long) = %w[cli config env].include?(source(long))

    # Resolved values as JSON (spec section 10).
    # @return [String] the documented result.
    def values_json
      out = {}
      chain_options.each do |o|
        v = @values[o.var]
        out[o.var] = o.secret && !v.nil? ? (v.is_a?(Array) ? v.map { "***" } : "***") : v
      end
      @selected.args.each { |a| out[a.name] = @values[a.name] }
      out["command"] = command_path unless @children.empty?
      Clyops.pretty_json(out)
    end

    # -- output -------------------------------------------------------------

    # Help text (spec section 7), for the selected command.
    # @return [String] the documented result.
    def usage
      ensure_help
      node = @selected
      options = chain_options
      width = @env.fetch("CLYOPS_MAX_WIDTH", "")
      max_width = width.match?(/\A[0-9]+\z/) && width.to_i.positive? ? width.to_i : 100
      longest = (options.map { |o| o.label.length } + node.children.map { |c| c.word.length }).max || 0
      indent = [50, [32, longest + 4].max].min
      text_width = [20, max_width - indent].max

      row = lambda do |label, text|
        left = "  #{label}"
        left = left.length < indent ? left.ljust(indent) : "#{left} "
        lines = Clyops.wrap_text(text, text_width)
        ["#{left}#{lines[0]}"] + lines[1..].map { |line| (" " * indent) + line }
      end
      annotate = ->(text, notes) { notes.empty? ? text : "#{text} (#{notes.join(', ')})" }

      sections = []
      line = "Usage: #{node.name}"
      line += " <command>" unless node.children.empty?
      node.args.each do |a|
        line += if a.variadic then " [<#{a.name}...>]"
                elsif !a.default.empty? then " [<#{a.name}>]"
                else " <#{a.name}>"
                end
      end
      sections << ["#{line} [OPTIONS]"]
      sections << Clyops.wrap_text(node.description, max_width) unless node.description.empty?

      io = [["Input:", node.stdin], ["Output:", node.stdout]].filter_map do |label, decl|
        next unless decl

        ctype = decl["contentType"]
        [label, decl["description"], ctype.empty? ? "" : "(#{ctype})"].reject(&:empty?).join(" ")
      end
      node.roles.each do |r|
        label = "#{r["direction"] == "in" ? "Input" : "Output"} [#{r["name"]}]:"
        ctype = r["contentType"]
        io << [label, r["description"], ctype.empty? ? "" : "(#{ctype})"].reject(&:empty?).join(" ")
      end
      sections << io unless io.empty?

      sections << (["Commands:"] + node.children.flat_map { |c| row.(c.word, c.description) }) unless node.children.empty?

      unless node.args.empty?
        lines = ["Positional Arguments:"]
        node.args.each do |a|
          notes = (a.variadic ? ["variadic"] : []) + (a.default.empty? ? [] : ["default: #{a.default}"])
          notes << "accepts: #{Clyops.describe_rule(a.rule)}" unless a.rule.empty?
          lines += row.(a.name, annotate.(a.description, notes))
        end
        sections << lines
      end

      commands = chain.reverse.flat_map { |n| n.commands }
      unless commands.empty?
        lines = ["Required Commands:"]
        commands.each do |cmd, desc, hint|
          status = which(cmd) ? "installed" : "not found"
          lines += row.("#{cmd} [#{status}]", hint.empty? ? desc : "#{desc} (#{hint})")
        end
        sections << lines
      end

      constraints = chain.reverse.flat_map { |n| n.constraints }
      list = ->(longs) { longs.map { |l| "--#{l}" }.join(", ") }
      options.map(&:group).uniq.each do |group|
        lines = ["#{group}:"]
        options.select { |o| o.group == group }.each do |o|
          notes = []
          notes << "required" if o.required
          notes << "multiple" if o.kind == "array"
          notes << "secret" if o.secret
          notes << "config: #{o.secret ? '***' : @config[o.long][0]}" if @config.key?(o.long)
          notes << "default: #{o.default}" unless o.default.empty?
          notes << "accepts: #{Clyops.describe_rule(o.rule)}" unless o.rule.empty?
          constraints.each do |c|
            longs = c["options"]
            next unless longs.include?(o.long)

            case c["type"]
            when "exclusive" then notes << "conflicts with: #{list.(longs - [o.long])}"
            when "requires" then notes << "requires: #{list.(longs[1..])}" if longs[0] == o.long
            when "oneOf" then notes << "one of: #{list.(longs)}"
            end
          end
          lines += row.(o.label, annotate.(o.description, notes))
        end
        sections << lines
      end

      sections << node.epilog.sub(/\n+\z/, "").split("\n", -1) unless node.epilog.empty?

      text = sections.map { |s| s.join("\n") }.join("\n\n")
      "#{text.split("\n", -1).map(&:rstrip).join("\n")}\n"
    end

    # JSON description of the CLI (spec section 8).
    # @return [String] the documented result.
    def json_schema
      ensure_help
      Clyops.pretty_json({ "clyops" => 1, "script" => @name }.merge(schema_node))
    end

    # Shell script that enables completion for this program (spec section 9):
    # eval "$(prog --completion bash)". nil for an unknown shell.
    # @param shell [Object] The shell value.
    # @return [String, nil] the script, or nil for an unsupported shell.
    def completion_script(shell)
      template = COMPLETION_SCRIPTS[shell]
      return nil if template.nil?

      template.gsub("__CLYOPS_FUNC__", @name.gsub(/[^A-Za-z0-9_]/, "_")).gsub("__CLYOPS_PROG__", @name)
    end

    # Tab-separated completion records (spec section 9). `words` are the words
    # typed after the program name; a program with commands follows them.
    # @param words [Array<String>] Words entered after the executable name.
    # @return [String] the documented result.
    def completion_data(words = [])
      ensure_help
      clean = ->(s) { s.tr("\t\n", "  ") }
      lines = ["#clyops-completion 1"]
      node, skip = follow_words(words)
      return "#{lines[0]}\n" unless node

      unless @children.empty?
        lines << "skip\t#{skip}"
        words = words.drop(skip)
        node.children.each { |c| lines << "cmd\t#{c.word}\t#{clean.(c.description)}" }
      end
      options = []
      n = node
      while n
        options.concat(n.options)
        n = n.parent
      end
      options.each do |o|
        short = o.short.empty? ? "-" : "-#{o.short}"
        if o.kind == "flag"
          lines << "opt\t--#{o.long}\t#{short}\tflag\tnone\t-\t#{clean.(o.description)}"
        else
          kind, values = Clyops.completion_record(o.rule, o.search_dirs, o.completer, words)
          lines << "opt\t--#{o.long}\t#{short}\tvalue\t#{kind}\t#{values.empty? ? '-' : values}\t#{clean.(o.description)}"
        end
        lines << "opt\t--no-#{o.long}\t-\tflag\tnone\t-\t#{clean.(o.description)}" if o.bool_like?
      end
      node.args.each do |a|
        kind, values = Clyops.completion_record(a.rule, [], a.completer, words)
        lines << "arg\t#{a.name}\t#{a.variadic ? 'variadic' : 'single'}\t#{kind}\t#{values.empty? ? '-' : values}\t#{clean.(a.description)}"
      end
      "#{lines.join("\n")}\n"
    end

    protected

    attr_reader :word, :parent, :children, :options, :args, :commands, :constraints, :description, :epilog, :stdin, :stdout, :roles

    def adopt(parent, word, description)
      @parent = parent
      @word = word
      @description = description
    end

    # An option by long (or short) name, in this level and its ancestors.
    def find_option(name, short)
      node = self
      while node
        opt = short ? node.by_short[name] : node.by_long[name]
        return opt if opt

        node = node.parent
      end
      nil
    end

    def by_long = @by_long
    def env_value(key) = @env[key]
    attr_accessor :fd_map_cache
    def by_short = @by_short

    def schema_node
      type_of = lambda do |o|
        r = o.rule
        next "boolean" if o.kind == "flag" || r == "bool"
        next "integer" if r.start_with?("int") || r == "port"
        next "number" if r.start_with?("float")
        next "choice" if r.start_with?("choice:")

        Clyops.path_rule?(r) ? "path" : "string"
      end
      (@parent ? { "name" => @word } : {}).merge(
        "description" => @description,
        "epilog" => @epilog,
        "arguments" => @args.map do |a|
          { "name" => a.name, "description" => a.description, "required" => !a.variadic && a.default.empty?,
            "isVariadic" => a.variadic, "default" => a.default, "validation" => a.rule,
            "schema" => Clyops.rule_schema(a.rule, @root, a.name), "dynamic" => !a.completer.nil? }
        end,
        "options" => @options.map do |o|
          { "name" => o.long, "shortName" => o.short, "variableName" => o.var, "description" => o.description,
            "default" => o.kind == "flag" ? "false" : o.default, "group" => o.group, "type" => type_of.(o),
            "isFlag" => o.kind == "flag", "isArray" => o.kind == "array", "required" => o.required,
            "validation" => o.rule, "choices" => o.rule.start_with?("choice:") ? o.rule[7..].split(",", -1) : [],
            "schema" => Clyops.rule_schema(o.rule, @root, "--#{o.long}"), "secret" => o.secret,
            "dynamic" => !o.completer.nil? }
        end,
        **(@parent ? {} : { "config" => @config_option.empty? ? nil : { "option" => @config_option, "prefixes" => @config_prefixes.dup } }),
        "requiredCommands" => @commands.map { |c, d, h| { "command" => c, "description" => d, "installHint" => h } },
        "effects" => @effects,
        "constraints" => @constraints,
        "stdin" => @stdin,
        "stdout" => @stdout,
        "roles" => @roles.map(&:dup),
        "commands" => @children.map { |c| c.schema_node }
      )
    end

    private

    # The command `words` select and how many words name it, or nil when they
    # stop at a command group (spec section 9).
    def follow_words(words)
      node = self
      skip = 0
      return [node, skip] if @children.empty?

      words.each do |w|
        child = node.children.find { |c| c.word == w }
        break unless child

        node = child
        skip += 1
      end
      return nil if !node.children.empty? && skip < words.length && !words[skip].start_with?("-")

      [node, skip]
    end

    # The selected command, its parent, ... up to this one.
    def chain
      out = []
      node = @selected
      while node
        out << node
        node = node.equal?(self) ? nil : node.parent
      end
      out
    end

    def chain_options = chain.flat_map { |n| n.options }

    # The declared role, searching the selected command then its ancestors.
    def find_role(name)
      chain.each do |node|
        decl = node.roles.find { |r| r["name"] == name }
        return decl if decl
      end
      nil
    end

    # CLYOPS_FDS, read once on the program and then removed from the process environment.
    def fd_mapping
      top = self
      top = top.parent while top.parent
      top.fd_map_cache ||= begin
        raw = top.env_value("CLYOPS_FDS")
        map = {}
        raw.to_s.split(",").map(&:strip).reject(&:empty?).each do |entry|
          m = entry.match(/\A([A-Za-z][A-Za-z0-9_.-]*):([0-9]+)\z/)
          if m && m[2].to_i >= 2
            map[m[1]] = m[2].to_i
          else
            Clyops.warn("Ignoring CLYOPS_FDS entry '#{entry}'")
          end
        end
        ENV.delete("CLYOPS_FDS") if raw && ENV["CLYOPS_FDS"] == raw
        map
      end
    end

    # Warn about each role the selected chain declares that CLYOPS_FDS maps to a closed descriptor.
    def warn_unopened_roles
      seen = {}
      chain.each do |node|
        node.roles.each do |r|
          name = r["name"]
          next if seen[name]

          seen[name] = true
          fd = fd_mapping[name]
          Clyops.warn("CLYOPS_FDS maps '#{name}' to #{fd}, but descriptor #{fd} isn't open") if fd && !mapped_fd(name)
        end
      end
    end

    # The descriptor CLYOPS_FDS maps to `name`, when it is open.
    def mapped_fd(name)
      fd = fd_mapping[name]
      return nil unless fd

      IO.for_fd(fd, autoclose: false)
      fd
    rescue SystemCallError, ArgumentError, NotImplementedError
      nil
    end

    def add_constraint(type, longs)
      longs.each { |l| raise DefinitionError, "Unknown option --#{l} in constraint" unless find_option(l, false) }
      @constraints << { "type" => type, "options" => longs }
      self
    end

    # Spec section 1.6: the first relationship that fails, from the program down.
    def check_constraints
      given = lambda do |long|
        v = @values[@selected.find_option(long, false).var]
        %w[cli config env].include?(source(long)) && v != false && v != []
      end
      chain.reverse.each do |node|
        node.constraints.each do |c|
          longs = c["options"]
          on = longs.select(&given)
          return "Options --#{on[0]} and --#{on[1]} cannot be used together" if c["type"] == "exclusive" && on.length > 1
          if c["type"] == "requires" && given.(longs[0])
            absent = longs[1..].find { |l| !given.(l) }
            return "Option --#{longs[0]} requires --#{absent}" if absent
          end
          return "One of #{longs.map { |l| "--#{l}" }.join(', ')} is required" if c["type"] == "oneOf" && on.empty?
        end
      end
      nil
    end

    def add(opt)
      raise DefinitionError, "Duplicate option --#{opt.long}" if @by_long.key?(opt.long)
      if !opt.short.empty? && (opt.short.length != 1 || @by_short.key?(opt.short))
        raise DefinitionError, "Invalid or duplicate short option -#{opt.short}"
      end
      opt.secret = opt.rule == "secret" || opt.rule.start_with?("secret:")
      opt.rule = opt.rule.delete_prefix("secret").delete_prefix(":") if opt.secret
      raise DefinitionError, "Unknown validation rule '#{opt.rule}' for --#{opt.long}" unless Clyops.known_rule?(opt.rule)

      @options << opt
      @by_long[opt.long] = opt
      @by_short[opt.short] = opt unless opt.short.empty?
      self
    end

    def add_arg(arg)
      raise DefinitionError, "Cannot mix commands and positional arguments" unless @children.empty?
      raise DefinitionError, "Argument #{arg.name} registered after a variadic argument" if @args.any?(&:variadic)
      raise DefinitionError, "Unknown validation rule '#{arg.rule}' for #{arg.name}" unless Clyops.known_rule?(arg.rule)

      @args << arg
      self
    end

    def ensure_help
      return if @by_long.key?("help")

      add(Option.new("HELP", "help", @by_short.key?("h") ? "" : "h", "flag", "", false,
                     "Show this help message and exit", "Global", "", [], false))
    end

    def which(cmd)
      @env.fetch("PATH", "").split(File::PATH_SEPARATOR).any? do |dir|
        path = File.join(dir, cmd)
        File.executable?(path) && !File.directory?(path)
      end
    end

    def set_cli(opt, value)
      if opt.kind == "array"
        current = @sources[opt.long] == "cli" ? @raw[opt.long] : []
        @raw[opt.long] = current + [value]
      else
        @raw[opt.long] = value
      end
      @sources[opt.long] = "cli"
    end

    def scan(argv)
      pos = 0
      rest = nil
      end_of_options = false
      i = 0
      while i < argv.length
        token = argv[i]
        i += 1
        if end_of_options || token == "-" || !token.start_with?("-")
          node = @selected
          if rest
            rest << token
          elsif !node.children.empty?
            child = node.children.find { |c| c.word == token }
            raise ParseError, "Unknown command: #{token}" unless child

            @selected = child
          elsif pos >= node.args.length
            raise ParseError, "Unexpected argument: #{token}"
          else
            arg = node.args[pos]
            pos += 1
            if arg.variadic
              rest = [token]
              @arg_raw[arg.name] = rest
            else
              @arg_raw[arg.name] = token
            end
          end
        elsif token == "--"
          end_of_options = true
        elsif token.start_with?("--")
          name, eq, value = token[2..].partition("=")
          opt = @selected.find_option(name, false)
          if opt && !eq.empty?
            if opt.kind == "flag"
              b = Clyops.bool_word(value)
              raise ParseError, "Option --#{name} expects a boolean value, got '#{value}'" if b.nil?

              value = b.to_s
            end
            set_cli(opt, value)
          elsif opt
            if opt.kind == "flag"
              set_cli(opt, "true")
            else
              raise ParseError, "Option --#{name} requires an argument" if i >= argv.length || argv[i].start_with?("--")

              set_cli(opt, argv[i])
              i += 1
            end
          elsif name.start_with?("no-") && eq.empty? && @selected.find_option(name[3..], false)
            target = @selected.find_option(name[3..], false)
            raise ParseError, "Option --#{name} can only be used with flag/boolean options" unless target.bool_like?

            set_cli(target, "false")
          else
            raise ParseError, "Unknown option: --#{name}"
          end
        else
          cluster = token[1..]
          cluster.each_char.with_index do |ch, j|
            opt = @selected.find_option(ch, true)
            raise ParseError, "Unknown option: -#{ch}" unless opt

            if opt.kind == "flag"
              set_cli(opt, "true")
              next
            end
            if j + 1 < cluster.length
              set_cli(opt, cluster[(j + 1)..])
              break
            end
            raise ParseError, "Option -#{ch} requires an argument" if i >= argv.length || argv[i].start_with?("-")

            set_cli(opt, argv[i])
            i += 1
            break
          end
        end
      end
    end

    def load_config
      opt = @selected.find_option(@config_option, false)
      return unless opt

      path = @raw[opt.long]
      source = "cli"
      if path.nil? && !@env[opt.var].to_s.empty?
        path = @env[opt.var]
        source = "env"
      end
      if path.nil? && !opt.default.empty?
        path = opt.default
        source = "default"
      end
      return if path.to_s.empty? || path == "disabled"

      resolved = Clyops.resolve_path(path, @cwd, opt.search_dirs)
      @raw[opt.long] = resolved
      @sources[opt.long] = source
      read_config(resolved, 0, {})

      @config.each do |key, (value, _)|
        target = @selected.find_option(key, false)
        next if target.nil? || target.equal?(opt) || @sources[key] == "cli"

        if target.kind == "flag"
          b = Clyops.bool_word(value)
          raise ParseError, "Config value for --#{key} must be a boolean, got '#{value}'" if b.nil?

          @raw[key] = b.to_s
        else
          @raw[key] = target.kind == "array" ? [value] : value
        end
        @sources[key] = "config"
      end
    end

    def read_config(path, depth, stack)
      raise ParseError, "Config include depth exceeded (10) while processing: #{path}" if depth > 10
      raise ParseError, "Config file not found: #{path}" unless File.file?(path)
      raise ParseError, "Circular config include detected: #{path}" if stack.key?(path)

      stack[path] = true
      dir = Clyops.dirname(path)
      File.read(path, encoding: "UTF-8").split("\n", -1).each do |line|
        line = line.delete_suffix("\r")
        trimmed = line.strip
        next if trimmed.empty? || trimmed.start_with?("#")

        if (m = line.match(/\A\s*@include\s+(.+)\z/))
          target = m[1].strip
          quoted = target.match(/\A(['"])(.*)\1\z/)
          target = quoted[2] if quoted
          read_config(Clyops.normpath(dir, target), depth + 1, stack)
          next
        end
        body = line
        unless @config_prefixes.empty?
          prefix = @config_prefixes.find { |p| line.start_with?(p) }
          next if prefix.nil?

          body = line[prefix.length..]
        end
        key, eq, value = body.partition("=")
        key = key.strip.delete_prefix("--")
        next if eq.empty? || key.empty?

        @config[key] = [value.strip, dir]
      end
      stack.delete(path)
    end

    def resolve
      raise ParseError, "Missing command" unless @selected.children.empty?

      options = chain_options
      args = @selected.args
      args.each do |arg|
        next if @arg_raw.key?(arg.name)

        if arg.variadic
          @arg_raw[arg.name] = []
        elsif arg.default.empty?
          raise ParseError, "Missing required positional argument: #{arg.name}"
        else
          @arg_raw[arg.name] = arg.default
        end
      end

      options.each do |opt|
        next if @sources.key?(opt.long)

        env_value = opt.kind == "array" ? nil : @env[opt.var]
        if !env_value.to_s.empty?
          if opt.kind == "flag"
            b = Clyops.bool_word(env_value)
            raise ParseError, "Environment variable #{opt.var} must be a boolean, got '#{env_value}'" if b.nil?

            env_value = b.to_s
          end
          @raw[opt.long] = env_value
          @sources[opt.long] = "env"
        elsif opt.kind == "flag"
          @raw[opt.long] = "false"
          @sources[opt.long] = "default"
        elsif !opt.default.empty?
          @raw[opt.long] = opt.default
          @sources[opt.long] = "default"
        end
      end

      # Path resolution: the base depends on where the value came from.
      options.each do |opt|
        next if !Clyops.path_rule?(opt.rule) || !@raw.key?(opt.long) || opt.long == @config_option

        base = case @sources[opt.long]
               when "cli" then @cwd
               when "config" then @config[opt.long][1]
               else @root
               end
        value = @raw[opt.long]
        # A bare program name stays as given (spec section 6).
        one = ->(v) { opt.rule == "file:executable" && Clyops.bare_program?(v) ? v : Clyops.resolve_path(v, base, opt.search_dirs) }
        @raw[opt.long] = value.is_a?(Array) ? value.map(&one) : one.(value)
      end
      args.each do |arg|
        next unless Clyops.path_rule?(arg.rule)

        value = @arg_raw[arg.name]
        one = ->(v) { arg.rule == "file:executable" && Clyops.bare_program?(v) ? v : Clyops.resolve_path(v, @cwd) }
        @arg_raw[arg.name] = value.is_a?(Array) ? value.map(&one) : one.(value)
      end

      convert = ->(v, rule, name) { !v.empty? && !rule.empty? ? Clyops.validate(v, rule, name) : v }
      options.each do |opt|
        raw = @raw[opt.long]
        @values[opt.var] = if raw.nil? then opt.kind == "array" ? [] : nil
                           elsif opt.kind == "flag" then raw == "true"
                           elsif raw.is_a?(Array) then raw.map { |v| convert.(v, opt.rule, "--#{opt.long}") }
                           else convert.(raw, opt.rule, "--#{opt.long}")
                           end
      end
      args.each do |arg|
        value = @arg_raw[arg.name]
        @values[arg.name] = value.is_a?(Array) ? value.map { |v| convert.(v, arg.rule, arg.name) } : convert.(value, arg.rule, arg.name)
      end
      @values["command"] = command_path unless @children.empty?
    end
  end
end
