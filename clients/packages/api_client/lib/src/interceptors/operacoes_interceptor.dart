import 'package:grpc/service_api.dart';

import '../operacoes_em_curso.dart';

/// Registra cada chamada unária em [OperacoesEmCurso] enquanto ela não termina.
final class OperacoesInterceptor implements ClientInterceptor {
  final OperacoesEmCurso _operacoes;

  OperacoesInterceptor(this._operacoes);

  @override
  ResponseFuture<R> interceptUnary<Q, R>(
    ClientMethod<Q, R> method,
    Q request,
    CallOptions options,
    ClientUnaryInvoker<Q, R> invoker,
  ) {
    final resposta = invoker(method, request, options);
    final encerrar = _operacoes.iniciar();
    // O erro é de quem chamou: aqui ele só encerra a contagem.
    resposta.then<void>((_) => encerrar(), onError: (Object _) => encerrar());
    return resposta;
  }

  @override
  ResponseStream<R> interceptStreaming<Q, R>(
    ClientMethod<Q, R> method,
    Stream<Q> requests,
    CallOptions options,
    ClientStreamingInvoker<Q, R> invoker,
  ) => invoker(method, requests, options);
}
