Project(name: "Test")

pre "build" do
    if files_changed("input.txt")
        puts "input.txt changed"
    end
end
