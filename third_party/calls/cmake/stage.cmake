# Накладання патчів на копію джерел у каталозі збірки: submodule і копія tgcalls лишаються як в
# upstream, тож їх можна звірити з ним одним diff.
find_program(KG_PATCH patch REQUIRED)

# Копія <copy> з каталогу <src> із патчами <patches>; решта — посилання <links>. Перекладається
# лише коли щось змінилось, інакше кожне налаштування перебирало б усе.
function(kg_stage name src)
    cmake_parse_arguments(ARG "" "" "COPY;LINKS" ${ARGN})
    set(dst ${CMAKE_CURRENT_BINARY_DIR}/stage/${name})
    file(GLOB patches CONFIGURE_DEPENDS ${CMAKE_CURRENT_SOURCE_DIR}/patches/${name}/*.patch)

    set(inputs ${patches})
    foreach (entry ${ARG_COPY})
        if (IS_DIRECTORY ${src}/${entry})
            file(GLOB_RECURSE files CONFIGURE_DEPENDS ${src}/${entry}/*)
            list(APPEND inputs ${files})
        else()
            list(APPEND inputs ${src}/${entry})
        endif()
    endforeach()
    set_property(DIRECTORY APPEND PROPERTY CMAKE_CONFIGURE_DEPENDS ${inputs})
    set(state "")
    foreach (file ${inputs})
        file(SHA256 ${file} hash)
        string(APPEND state "${file} ${hash}\n")
    endforeach()

    set(old "")
    if (EXISTS ${dst}.state)
        file(READ ${dst}.state old)
    endif()
    if (NOT old STREQUAL state)
        file(REMOVE_RECURSE ${dst})
        file(REMOVE ${dst}.state)
        file(MAKE_DIRECTORY ${dst})
        foreach (entry ${ARG_COPY})
            file(COPY ${src}/${entry} DESTINATION ${dst})
        endforeach()
        foreach (entry ${ARG_LINKS})
            file(CREATE_LINK ${src}/${entry} ${dst}/${entry} SYMBOLIC)
        endforeach()
        foreach (patch ${patches})
            # fuzz=0: патч, що ліг «приблизно», міг би лишити кодек увімкненим.
            execute_process(
                COMMAND ${KG_PATCH} -p1 --batch --forward --fuzz=0 --no-backup-if-mismatch -i ${patch}
                WORKING_DIRECTORY ${dst}
                OUTPUT_VARIABLE output ERROR_VARIABLE output RESULT_VARIABLE result)
            if (NOT result EQUAL 0)
                message(FATAL_ERROR "${patch}:\n${output}")
            endif()
        endforeach()
        file(WRITE ${dst}.state "${state}")
    endif()
endfunction()
