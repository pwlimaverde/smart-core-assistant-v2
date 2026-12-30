import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:api_client/api_client.dart';
import 'package:fixnum/fixnum.dart';
import 'package:grpc/grpc.dart' show Server, ServiceCall;

/// Servidor de mentira na própria máquina: gRPC (HTTP/2) para os contratos e
/// HTTP para as fotos. O app fala com ele pelo transporte de produção, então o
/// teste cobre também a rede, o token e a conversão do protobuf.
///
/// Todos os dados são fictícios.
final class ServidorFalso {
  final admin = AdminFalso();
  final auth = AuthFalso();
  late final Server _grpc;
  late final HttpServer _http;

  /// Quantas vezes a foto foi baixada.
  int fotosServidas = 0;

  String get endpoint => 'tcp://127.0.0.1:${_grpc.port}';

  Future<void> subir({required List<int> foto}) async {
    _grpc = Server.create(services: [auth, admin]);
    await _grpc.serve(address: InternetAddress.loopbackIPv4, port: 0);
    _http = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    _http.listen((pedido) {
      if (pedido.uri.path == '/foto.png') {
        fotosServidas++;
        pedido.response
          ..headers.contentType = ContentType('image', 'png')
          ..add(foto);
      } else {
        pedido.response.statusCode = HttpStatus.notFound;
      }
      unawaited(pedido.response.close());
    });
    admin.fotoUrl = 'http://127.0.0.1:${_http.port}/foto.png';
  }

  /// Cada cenário começa dos mesmos dados.
  void reiniciar() {
    fotosServidas = 0;
    admin.reiniciar();
  }

  Future<void> parar() async {
    await _http.close(force: true);
    // O encerramento gracioso espera o fluxo de atendimentos, que não termina.
    await _grpc.shutdown().timeout(
      const Duration(seconds: 2),
      onTimeout: () {},
    );
  }
}

final class AuthFalso extends AuthServiceBase {
  static const senha = 'senha-ficticia';

  /// Token só com o que o app lê; a assinatura quem confere é o servidor.
  static String _token() {
    String parte(Object json) =>
        base64Url.encode(utf8.encode(jsonEncode(json))).replaceAll('=', '');
    final vence = DateTime.now().add(const Duration(days: 1));
    return [
      parte({'alg': 'none'}),
      parte({
        'sub': '42',
        'tenant_id': 'tenant-ficticio',
        'scopes': ['tenant:admin'],
        'is_superuser': false,
        'exp': vence.millisecondsSinceEpoch ~/ 1000,
      }),
      'assinatura',
    ].join('.');
  }

  @override
  Future<AuthResponse> login(ServiceCall call, LoginRequest request) async {
    print('DIAG ${DateTime.now()} login email=${request.email} senhaOk=${request.password == senha}');
    if (request.password != senha) {
      throw const GrpcError.unauthenticated('credenciais inválidas');
    }
    return AuthResponse(
      accessToken: _token(),
      refreshToken: 'renovacao-ficticia',
    );
  }

  /// Recusa sempre: todo cenário passa pela tela de login, e nenhum depende da
  /// sessão que o anterior deixou guardada.
  @override
  Future<AuthResponse> refresh(ServiceCall call, RefreshRequest request) {
      print('DIAG ${DateTime.now()} refresh');
      throw const GrpcError.unauthenticated('sessão encerrada');
  }

  @override
  Object? noSuchMethod(Invocation invocation) =>
      throw GrpcError.unimplemented('${invocation.memberName}');
}

/// Só os RPCs que os cenários usam. Os outros respondem `unimplemented`, como
/// um servidor antigo, e ficam em [semResposta].
final class AdminFalso extends AdminServiceBase {
  static final _criadoEm = DateTime(2026, 1, 10);

  String fotoUrl = '';
  String versaoPublicada = '';
  final semResposta = <String>{};

  var contatos = <MyContato>[];
  var clientes = <MyCliente>[];

  final importacoes = <ImportarContatosDeArquivoRequest>[];
  final iaDeContato = <DefinirIaDoContatoRequest>[];
  final iaEmLote = <DefinirIaDosContatosEmLoteRequest>[];
  final clientesCriados = <CreateMyClienteRequest>[];
  final encaminhamentos = <EncaminharMensagensRequest>[];
  final juncoes = <JuntarContatosRequest>[];
  final canaisConsultados = <String>[];

  static Int64 _ms(DateTime d) => Int64(d.millisecondsSinceEpoch);

  static MyContato _contato(
    int id,
    String nome,
    String telefone, {
    String origem = '',
    String cargo = '',
    DateTime? cadastradoEm,
  }) => MyContato(
    id: id,
    nomeContato: nome,
    telefone: telefone,
    ativo: true,
    iaAtiva: true,
    origem: origem,
    cargo: cargo,
    ultimaInteracao: _ms(DateTime.now()),
    cadastradoEm: _ms(cadastradoEm ?? _criadoEm),
  );

  void reiniciar() {
    versaoPublicada = '';
    contatos = [
      _contato(1, 'Ana Modelo', '5511900000001', cargo: 'Compras'),
      _contato(
        2,
        'Ana M. (celular novo)',
        '5511900000002',
        cargo: 'Gerente de compras',
        cadastradoEm: DateTime(2026, 6, 1),
      ),
      _contato(3, 'Bruno Exemplo', '5511900000003'),
    ];
    clientes = [];
    importacoes.clear();
    iaDeContato.clear();
    iaEmLote.clear();
    clientesCriados.clear();
    encaminhamentos.clear();
    juncoes.clear();
    canaisConsultados.clear();
  }

  @override
  Object? noSuchMethod(Invocation invocation) {
    final nome = '${invocation.memberName}';
    semResposta.add(nome);
    throw GrpcError.unimplemented(nome);
  }

  // ---- abertura do app -----------------------------------------------------

  @override
  Future<GetMyOnboardingProgressResponse> getMyOnboardingProgress(
    ServiceCall call,
    GetMyOnboardingProgressRequest request,
  ) async {
    print('DIAG ${DateTime.now()} progresso auth=${call.clientMetadata?['authorization'] != null}');
    // A sessão chega como na produção: pelo cabeçalho.
    if (call.clientMetadata?['authorization']?.startsWith('Bearer ') != true) {
      throw const GrpcError.unauthenticated('sem token');
    }
    return GetMyOnboardingProgressResponse(
      concluido: true,
      assinaturaStatus: 'ACTIVE',
    );
  }

  @override
  Future<ListMyWhatsappInstancesResponse> listMyWhatsappInstances(
    ServiceCall call,
    ListMyWhatsappInstancesRequest request,
  ) async => ListMyWhatsappInstancesResponse();

  @override
  Future<GetVersaoDoAppResponse> getVersaoDoApp(
    ServiceCall call,
    GetVersaoDoAppRequest request,
  ) async {
    if (request.canal.isEmpty) return GetVersaoDoAppResponse();
    canaisConsultados.add(request.canal);
    return GetVersaoDoAppResponse(versao: versaoPublicada);
  }

  // ---- quadro e conversa ---------------------------------------------------

  /// Aberto até o app desistir, como o de verdade.
  @override
  Stream<AtendimentoEvent> streamAtendimentos(
    ServiceCall call,
    StreamAtendimentosRequest request,
  ) {
    late final StreamController<AtendimentoEvent> saida;
    saida = StreamController<AtendimentoEvent>(
      onListen: () => saida.add(
        AtendimentoEvent(
          eventType: 'stream.conectado',
          tenantId: 'tenant-ficticio',
          payload: '{}',
        ),
      ),
    );
    return saida.stream;
  }

  @override
  Future<ListMyFluxosResponse> listMyFluxos(
    ServiceCall call,
    ListMyFluxosRequest request,
  ) async => ListMyFluxosResponse(
    fluxos: [MyFluxo(id: 1, nome: 'Atendimento', ativo: true)],
  );

  @override
  Future<ListMyEtapasFluxoResponse> listMyEtapasFluxo(
    ServiceCall call,
    MyFluxoIdRequest request,
  ) async => ListMyEtapasFluxoResponse(
    etapas: [
      for (final (id, nome, tipo) in [
        (1, 'Fila', 'fila'),
        (2, 'Em atendimento', 'trabalho'),
        (3, 'Resolvido', 'finalizacao'),
      ])
        MyEtapaFluxo(
          id: id,
          fluxoId: 1,
          nome: nome,
          ordem: id,
          tipoEtapa: tipo,
          ativo: true,
        ),
    ],
  );

  @override
  Future<ListAtendimentosResponse> listAtendimentos(
    ServiceCall call,
    ListAtendimentosRequest request,
  ) async => ListAtendimentosResponse(
    atendimentos: [
      AtendimentoResumo(
        id: 7,
        contatoId: 1,
        status: 'em_atendimento',
        fluxoAtendimentoId: 1,
        etapaAtualId: 2,
        prioridade: 'normal',
        dataInicio: _ms(_criadoEm),
        dataUltimaMensagem: _ms(_criadoEm),
        contatoNome: 'Ana Modelo',
        contatoTelefone: '5511900000001',
      ),
    ],
  );

  static const mensagens = [
    (101, 'cliente', 'Bom dia! Preciso de 500 cartões.'),
    (102, 'cliente', 'Papel couché, frente e verso.'),
    (103, 'atendente', 'Certo, envio a proposta hoje.'),
    (104, 'cliente', 'Perfeito, obrigada!'),
  ];

  @override
  Future<GetThreadResponse> getThread(
    ServiceCall call,
    GetThreadRequest request,
  ) async => GetThreadResponse(
    mensagens: [
      if (!request.hasBeforeId() || request.beforeId == 0)
        for (final (i, (id, remetente, texto)) in mensagens.indexed)
          MensagemThread(
            id: id,
            atendimentoId: 7,
            tipo: 'texto',
            conteudo: texto,
            remetente: remetente,
            timestamp: _ms(_criadoEm.add(Duration(hours: 9, minutes: i))),
            statusEnvio: 'sent',
          ),
    ],
  );

  @override
  Future<ObterContatoDoAtendimentoResponse> obterContatoDoAtendimento(
    ServiceCall call,
    ObterContatoDoAtendimentoRequest request,
  ) async => ObterContatoDoAtendimentoResponse(
    contatoId: 1,
    nome: 'Ana Modelo',
    telefone: '5511900000001',
    iaAtiva: true,
  );

  @override
  Future<DetalheAtendimentoResponse> getDetalheAtendimento(
    ServiceCall call,
    AtendimentoIdRequest request,
  ) async => DetalheAtendimentoResponse(botPodeAtender: true);

  @override
  Future<MarcarAtendimentoLidoResponse> marcarAtendimentoLido(
    ServiceCall call,
    MarcarAtendimentoLidoRequest request,
  ) async => MarcarAtendimentoLidoResponse();

  @override
  Future<ListarDestinosEncaminhamentoResponse> listarDestinosEncaminhamento(
    ServiceCall call,
    ListarDestinosEncaminhamentoRequest request,
  ) async => ListarDestinosEncaminhamentoResponse(
    destinos: [
      for (final (id, nome) in [
        (21, 'Bruno Exemplo'),
        (22, 'Carla Fictícia'),
        (23, 'Diego Inventado'),
      ])
        DestinoDeEncaminhamento(
          atendimentoId: id,
          contatoNome: nome,
          contatoTelefone: '55119000000$id',
          status: 'em_atendimento',
        ),
    ],
  );

  @override
  Future<EncaminharMensagensResponse> encaminharMensagens(
    ServiceCall call,
    EncaminharMensagensRequest request,
  ) async {
    encaminhamentos.add(request);
    return EncaminharMensagensResponse(
      resultados: [
        for (final destino in request.atendimentoIds)
          ResultadoDoEncaminhamento(
            atendimentoId: destino,
            aceito: true,
            messageIds: [
              for (final id in request.mensagemIds) destino * 1000 + id,
            ],
          ),
      ],
    );
  }

  // ---- contatos ------------------------------------------------------------

  @override
  Future<ListMyContatosResponse> listMyContatos(
    ServiceCall call,
    ListMyContatosRequest request,
  ) async => ListMyContatosResponse(
    contatos: contatos,
    total: Int64(contatos.length),
  );

  @override
  Future<ListarSugestoesDeUniaoResponse> listarSugestoesDeUniao(
    ServiceCall call,
    ListarSugestoesDeUniaoRequest request,
  ) async => ListarSugestoesDeUniaoResponse();

  /// Lê o CSV que chegou, como o servidor: a prévia só conta, e a confirmação
  /// grava se o número e o resumo do arquivo baterem com os da prévia.
  @override
  Future<ImportarContatosDeArquivoResponse> importarContatosDeArquivo(
    ServiceCall call,
    ImportarContatosDeArquivoRequest request,
  ) async {
    importacoes.add(request);
    final linhas = const LineSplitter()
        .convert(utf8.decode(request.conteudo))
        .skip(1)
        .where((l) => l.trim().isNotEmpty)
        .map((l) => l.split(','))
        .toList();
    final resumo = 'resumo-${request.conteudo.length}';
    final aplicar =
        !request.simulacao &&
        request.esperado == linhas.length &&
        request.conteudoSha256 == resumo;
    if (aplicar) {
      for (final (i, colunas) in linhas.indexed) {
        contatos.add(
          _contato(
            100 + i,
            colunas[0].trim(),
            colunas[1].trim(),
            origem: 'arquivo',
          )..iaAtiva = request.iaAtiva,
        );
      }
    }
    return ImportarContatosDeArquivoResponse(
      simulacao: request.simulacao,
      aplicado: aplicar,
      formato: 'csv',
      conteudoSha256: resumo,
      registrosNoArquivo: linhas.length,
      numerosGerados: linhas.length,
      contagens: ContagensDeImportacao(
        novos: linhas.length,
        aAplicar: linhas.length,
      ),
    );
  }

  @override
  Future<SimpleOkResponse> definirIaDoContato(
    ServiceCall call,
    DefinirIaDoContatoRequest request,
  ) async {
    iaDeContato.add(request);
    contatos.singleWhere((c) => c.id == request.id).iaAtiva =
        request.habilitado;
    return SimpleOkResponse(sucesso: true);
  }

  @override
  Future<DefinirIaDosContatosEmLoteResponse> definirIaDosContatosEmLote(
    ServiceCall call,
    DefinirIaDosContatosEmLoteRequest request,
  ) async {
    iaEmLote.add(request);
    final mudam = contatos
        .where((c) => c.iaAtiva != request.habilitado)
        .toList();
    final aplicar = !request.simulacao && request.esperado == mudam.length;
    if (aplicar) {
      for (final c in mudam) {
        c.iaAtiva = request.habilitado;
      }
    }
    return DefinirIaDosContatosEmLoteResponse(
      simulacao: request.simulacao,
      aplicado: aplicar,
      totalNoFiltro: contatos.length,
      aAlterar: mudam.length,
      jaNoEstado: contatos.length - mudam.length,
    );
  }

  ContatoDaUniao _daUniao(MyContato c) => ContatoDaUniao(
    id: c.id,
    nome: c.nomeContato,
    telefone: c.telefone,
    criadoEm: c.cadastradoEm,
    numeros: 1,
    conversas: c.id,
    iaAtiva: c.iaAtiva,
  );

  @override
  Future<PreverUniaoDeContatosResponse> preverUniaoDeContatos(
    ServiceCall call,
    PreverUniaoDeContatosRequest request,
  ) async {
    MyContato achar(int id) => contatos.singleWhere((c) => c.id == id);
    final fica = achar(request.principalId);
    final sai = achar(request.unidoId);
    return PreverUniaoDeContatosResponse(
      principal: _daUniao(fica),
      unido: _daUniao(sai),
      conflitos: [
        ConflitoDaUniao(
          campo: 'cargo',
          doPrincipal: fica.cargo,
          doUnido: sai.cargo,
        ),
      ],
      iaAtiva: true,
      resumo: 'previa-${fica.id}-${sai.id}',
    );
  }

  @override
  Future<JuntarContatosResponse> juntarContatos(
    ServiceCall call,
    JuntarContatosRequest request,
  ) async {
    juncoes.add(request);
    final sai = contatos.singleWhere((c) => c.id == request.unidoId);
    contatos.remove(sai);
    final fica = contatos.singleWhere((c) => c.id == request.principalId);
    if (request.camposDoUnido.contains('cargo')) fica.cargo = sai.cargo;
    return JuntarContatosResponse(
      uniaoId: 1,
      conversas: sai.id,
      numeros: 1,
    );
  }

  // ---- não atender e clientes ----------------------------------------------

  @override
  Future<ListMyNumerosIgnoradosResponse> listMyNumerosIgnorados(
    ServiceCall call,
    ListMyNumerosIgnoradosRequest request,
  ) async => ListMyNumerosIgnoradosResponse(
    itens: [
      MyNumeroIgnorado(
        id: 1,
        nome: 'Contador Fictício',
        telefone: '5511900000031',
        ativo: true,
        criadoEm: _ms(_criadoEm),
        fotoUrl: fotoUrl,
        contatoId: 31,
      ),
      MyNumeroIgnorado(
        id: 2,
        nome: 'Fornecedor Inventado',
        telefone: '5511900000032',
        ativo: true,
        criadoEm: _ms(_criadoEm),
      ),
    ],
  );

  @override
  Future<ListMyClientesResponse> listMyClientes(
    ServiceCall call,
    ListMyClientesRequest request,
  ) async => ListMyClientesResponse(clientes: clientes);

  @override
  Future<ConsultarCnpjResponse> consultarCnpj(
    ServiceCall call,
    ConsultarCnpjRequest request,
  ) async => ConsultarCnpjResponse(
    encontrado: true,
    fonte: 'Fonte fictícia',
    consultadoEm: _ms(_criadoEm),
    ramoSugerido: '18.13-0-01 — Impressão de material publicitário',
    observacoesSugeridas: 'Dados públicos fictícios.',
    cartao: CartaoCnpj(
      razaoSocial: 'EMPRESA FICTICIA LTDA',
      nomeFantasia: 'Gráfica de Mentira',
      situacaoCadastral: 'ATIVA',
      cnaePrincipal: '1813001',
      cnaePrincipalDescricao: 'Impressão de material publicitário',
      cep: '01000000',
      logradouro: 'Rua Inventada',
      numero: '100',
      bairro: 'Centro',
      cidade: 'São Paulo',
      uf: 'SP',
      telefone: '1130000000',
      email: 'contato@exemplo.com',
    ),
  );

  @override
  Future<MyClienteResponse> createMyCliente(
    ServiceCall call,
    CreateMyClienteRequest request,
  ) async {
    clientesCriados.add(request);
    final cliente = MyCliente(id: 1, dados: request.dados, ativo: true);
    clientes.add(cliente);
    return MyClienteResponse(cliente: cliente);
  }
}
