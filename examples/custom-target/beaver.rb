build_dir "build"

Project(name: "MyProject")

Custom::Library(
    name: "SomeLibrary",
    language: :c,
    cflags: ["-std=c11", "-DHAVE_SOME_LIB"],
    artifacts: {
        staticlib: "libsomelib.a"
    },
    build: proc { |cflags, lflags, build_dir:|
        warn "PWD: #{Dir.pwd}"
        puts "Building SomeLibrary"
        obj_file = File.join build_dir, "lib.o"
        sh "clang -c lib.c #{cflags.join(" ")} #{lflags.join(" ")} -o #{obj_file}"
        sh "ar -rcs #{File.join(build_dir, "libsomelib.a")} #{obj_file}"
    }
)

C::Executable(
    name: "Test",
    sources: "main.c",
    dependencies: ["SomeLibrary"]
)
